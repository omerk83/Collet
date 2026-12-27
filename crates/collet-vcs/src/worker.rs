//! Writing entries off the frame.

use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::JoinHandle;

use crate::{Files, NewEntry, Result, VersionError, VersionStore};

/// Makes the files of an entry. Runs on the writer thread, so building them (serialising a
/// project) costs the frame nothing.
type Make = Box<dyn FnOnce() -> Files + Send>;

enum Job {
    Record(NewEntry, Make),
    Squash(usize, NewEntry, Make),
    Flush(Sender<()>),
}

/// A [`VersionStore`] with a writer thread. [`History::record`] and [`History::squash`] return
/// at once; the thread writes them in the order given. Reads wait for the writes before them
/// ([`History::store`]), so a read always sees every entry recorded before it.
pub struct History<S: VersionStore + Send + 'static> {
    store: Arc<Mutex<S>>,
    jobs: Option<Sender<Job>>,
    thread: Option<JoinHandle<()>>,
    /// The first failure of a background write, reported by the next [`History::flush`].
    failure: Arc<Mutex<Option<String>>>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

impl<S: VersionStore + Send + 'static> History<S> {
    /// Starts the writer thread for `store`.
    pub fn new(store: S) -> Self {
        let store = Arc::new(Mutex::new(store));
        let failure = Arc::new(Mutex::new(None));
        let (jobs, inbox) = channel::<Job>();
        let (worker_store, worker_failure) = (Arc::clone(&store), Arc::clone(&failure));
        let thread = std::thread::spawn(move || {
            for job in inbox {
                let result = match job {
                    Job::Record(entry, files) => {
                        lock(&worker_store).record(&entry, &files()).map(drop)
                    }
                    Job::Squash(count, entry, files) => lock(&worker_store)
                        .squash(count, &entry, &files())
                        .map(drop),
                    Job::Flush(done) => {
                        let _ = done.send(());
                        Ok(())
                    }
                };
                if let Err(e) = result {
                    lock(&worker_failure).get_or_insert(e.to_string());
                }
            }
        });
        Self {
            store,
            jobs: Some(jobs),
            thread: Some(thread),
            failure,
        }
    }

    fn send(&self, job: Job) -> Result<()> {
        self.jobs
            .as_ref()
            .and_then(|j| j.send(job).ok())
            .ok_or(VersionError::Stopped)
    }

    /// Queues an entry.
    pub fn record(&self, entry: NewEntry, files: Files) -> Result<()> {
        self.record_with(entry, move || files)
    }

    /// Queues an entry whose files `make` builds on the writer thread.
    pub fn record_with(
        &self,
        entry: NewEntry,
        make: impl FnOnce() -> Files + Send + 'static,
    ) -> Result<()> {
        self.send(Job::Record(entry, Box::new(make)))
    }

    /// Queues the replacement of the newest `count` entries by one (see
    /// [`VersionStore::squash`]).
    pub fn squash(&self, count: usize, entry: NewEntry, files: Files) -> Result<()> {
        self.squash_with(count, entry, move || files)
    }

    /// Like [`History::squash`], with files built on the writer thread.
    pub fn squash_with(
        &self,
        count: usize,
        entry: NewEntry,
        make: impl FnOnce() -> Files + Send + 'static,
    ) -> Result<()> {
        self.send(Job::Squash(count, entry, Box::new(make)))
    }

    /// Waits until everything queued is written. Returns the first failure since the last
    /// call, if there was one.
    pub fn flush(&self) -> Result<()> {
        let (done, wait) = channel();
        self.send(Job::Flush(done))?;
        wait.recv().map_err(|_| VersionError::Stopped)?;
        match lock(&self.failure).take() {
            Some(message) => Err(VersionError::Store(message)),
            None => Ok(()),
        }
    }

    /// The store, after everything queued is written. Held while the guard lives, which stops
    /// the writer for that time: keep it short.
    pub fn store(&self) -> Result<MutexGuard<'_, S>> {
        self.flush()?;
        Ok(lock(&self.store))
    }
}

impl<S: VersionStore + Send + 'static> Drop for History<S> {
    fn drop(&mut self) {
        self.jobs = None;
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}
