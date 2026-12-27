//! One writer per project folder.
//!
//! A program that changes a project (the window, a headless `collet-mcp`) holds an exclusive
//! lock on `<folder>/.collet/lock` for as long as it has the project open. A second one asks
//! for the same lock and is told the folder is busy, so two programs never write one project.
//!
//! The lock is the operating system's file lock (`File::try_lock`: `flock` on Unix,
//! `LockFileEx` on Windows), not the existence of the file. The system lets go of it when the
//! holder ends, also when it crashes or is killed, so a lock is never stale: the file stays
//! behind empty and the next program locks it again. The file holds nothing; on Windows other
//! programs could not read it anyway while it is locked.
//!
//! Known limit: some network file systems do not honour file locks. A project on such a
//! share is not protected.

use std::fs::{File, OpenOptions, TryLockError};
use std::path::{Path, PathBuf};

/// The lock file, relative to the project folder.
pub const LOCK_FILE: &str = ".collet/lock";

/// Why the lock could not be taken.
#[derive(Debug, thiserror::Error)]
pub enum LockError {
    /// Another program (or another session in this one) holds it.
    #[error(
        "`{0}` is open in another Collet window or server; close it there first, or let the \
         chat drive that window"
    )]
    Busy(PathBuf),
    /// The lock file could not be made or locked.
    #[error("locking `{path}`: {source}")]
    Io {
        /// The lock file.
        path: PathBuf,
        /// The cause.
        source: std::io::Error,
    },
}

/// An exclusive hold on a project folder; let go when dropped.
#[derive(Debug)]
pub struct ProjectLock {
    file: File,
    folder: PathBuf,
}

impl ProjectLock {
    /// Takes the lock on `folder`, or says it is busy. Never waits.
    pub fn acquire(folder: &Path) -> Result<Self, LockError> {
        let path = folder.join(LOCK_FILE);
        let failed = |source| LockError::Io {
            path: path.clone(),
            source,
        };
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(failed)?;
        }
        let file = OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(&path)
            .map_err(failed)?;
        match file.try_lock() {
            Ok(()) => Ok(Self {
                file,
                folder: folder.to_owned(),
            }),
            Err(TryLockError::WouldBlock) => Err(LockError::Busy(folder.to_owned())),
            Err(TryLockError::Error(e)) => Err(failed(e)),
        }
    }

    /// The folder it holds.
    pub fn folder(&self) -> &Path {
        &self.folder
    }

    /// True if some program holds the lock on `folder` now. Takes it for a moment to find
    /// out, so it is only a hint: the answer can change at once.
    pub fn is_held(folder: &Path) -> bool {
        matches!(Self::acquire(folder), Err(LockError::Busy(_)))
    }
}

impl Drop for ProjectLock {
    fn drop(&mut self) {
        // Closing the file lets go as well; unlocking first says so.
        let _ = self.file.unlock();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_holder_at_a_time() {
        let folder = std::env::temp_dir().join(format!("collet-lock-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        let first = ProjectLock::acquire(&folder).expect("free");
        assert!(matches!(
            ProjectLock::acquire(&folder),
            Err(LockError::Busy(_))
        ));
        assert!(ProjectLock::is_held(&folder));
        drop(first);
        assert!(!ProjectLock::is_held(&folder));
        let again = ProjectLock::acquire(&folder).expect("free again");
        drop(again);
        std::fs::remove_dir_all(&folder).expect("cleanup");
    }
}
