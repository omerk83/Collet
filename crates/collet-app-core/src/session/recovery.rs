//! Auto-save and crash recovery (ADR-0042).
//!
//! While a session has unsaved changes it keeps a copy of the whole document in
//! `.collet/recovery/`, rewritten after every change. The project's own files are only ever
//! written by Save. A save, a clean close or "Don't Save" removes the copy; a crash or a kill
//! leaves it, and the next session on the project offers to restore it.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use collet_commands::snapshot::Snapshot;
use collet_commands::{Bus, FileSink};
use collet_core::RandomIds;
use collet_doc::{MemFiles, load};
use serde::{Deserialize, Serialize};

use super::{Session, SessionError, WORK_DIR, io};
use crate::lock::ProjectLock;
use crate::package;

/// The entry of [`Snapshot::canonical`] that is not a project file.
const WORKING_STATE: &str = "<working-state>";

/// The format of the recovery copy.
const VERSION: u32 = 1;

#[derive(Serialize, Deserialize)]
struct Stored {
    version: u32,
    /// Digest of the saved document these changes were made on.
    base: String,
    /// When it was written, in seconds since 1970.
    written: u64,
    /// The document as [`Snapshot::canonical`] gives it.
    files: BTreeMap<String, String>,
}

/// Unsaved work found when a project was opened.
pub struct Recovery {
    path: PathBuf,
    written: u64,
    document: Snapshot,
}

impl Recovery {
    /// How long ago it was written, in words.
    pub fn age(&self) -> String {
        age(now().saturating_sub(self.written))
    }

    /// Digest of the document it would restore.
    pub fn digest(&self) -> Result<String, SessionError> {
        Ok(self.document.digest()?)
    }
}

fn age(seconds: u64) -> String {
    let (count, unit) = match seconds {
        0..60 => return "less than a minute ago".to_owned(),
        60..3_600 => (seconds / 60, "minute"),
        3_600..86_400 => (seconds / 3_600, "hour"),
        _ => (seconds / 86_400, "day"),
    };
    let plural = if count == 1 { "" } else { "s" };
    format!("{count} {unit}{plural} ago")
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or(Duration::ZERO)
        .as_secs()
}

/// The recovery copies in a working folder, newest first.
fn copies(folder: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(folder.join(WORK_DIR).join("recovery")) else {
        return Vec::new();
    };
    let mut found: Vec<(SystemTime, PathBuf)> = entries
        .filter_map(|entry| entry.ok())
        .filter(|entry| entry.path().extension().is_some_and(|e| e == "json"))
        .map(|entry| {
            let when = entry.metadata().and_then(|m| m.modified());
            (when.unwrap_or(UNIX_EPOCH), entry.path())
        })
        .collect();
    found.sort_by_key(|entry| std::cmp::Reverse(entry.0));
    found.into_iter().map(|(_, path)| path).collect()
}

/// True if the project at `location` (a folder or a `.colletprt` file) has unsaved work left
/// over and no program has it open.
pub fn has_recovery(location: &Path) -> bool {
    let folder = if package::is_package(location) {
        package::work_folder(location)
    } else {
        location.to_owned()
    };
    !copies(&folder).is_empty() && !ProjectLock::is_held(&folder)
}

fn read(path: &Path) -> Result<(Stored, Snapshot), String> {
    let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
    let damaged = |_| "the recovery copy is damaged".to_owned();
    let mut copy: Stored = serde_json::from_str(&text).map_err(damaged)?;
    if copy.version != VERSION {
        return Err("it was written by another version of Collet".to_owned());
    }
    let working = copy.files.remove(WORKING_STATE);
    let files = MemFiles {
        files: std::mem::take(&mut copy.files),
    };
    let mut document = Snapshot::new(load(&files).map_err(|e| e.to_string())?.project);
    if let Some(working) = working {
        #[derive(Deserialize)]
        struct Working<R, C> {
            rollback: R,
            #[serde(default)]
            configurations: C,
        }
        let working: Working<_, std::collections::BTreeMap<_, _>> =
            serde_json::from_str(&working).map_err(|e| e.to_string())?;
        document.rollback = working.rollback;
        document.active = working.configurations;
    }
    Ok((copy, document))
}

/// The digest of what Save has put on disk: the document without its working state.
pub(super) fn disk_digest(document: &Snapshot) -> Result<String, SessionError> {
    Ok(Snapshot::new(document.project.clone()).digest()?)
}

impl Session {
    /// Where this session keeps its copy.
    pub(super) fn recovery_path(&self) -> PathBuf {
        let name = self.journal.file_stem().unwrap_or_default();
        let mut path = self.folder.join(WORK_DIR).join("recovery").join(name);
        path.set_extension("json");
        path
    }

    /// Brings the recovery copy up to date: written if the document has unsaved changes,
    /// removed if it has none. A failure to write is kept in [`Session::autosave_error`].
    pub(super) fn autosave(&mut self) {
        let digest = self.bus.digest();
        let dirty = digest != self.saved;
        if dirty && self.autosaved.as_deref() == Some(digest) {
            return;
        }
        let path = self.recovery_path();
        let done = if dirty {
            self.autosaved = Some(digest.to_owned());
            self.write_copy(&path)
        } else {
            self.autosaved = None;
            remove_if_there(&path).map_err(|e| e.to_string())
        };
        // With nothing unsaved there is nothing a crash could lose.
        self.autosave_error = match done {
            Err(e) if dirty => {
                // Tried again after the next change.
                self.autosaved = None;
                Some(format!("could not write {}: {e}", path.display()))
            }
            _ => None,
        };
    }

    /// Why the unsaved work is not protected, while auto-save is failing.
    pub fn autosave_error(&self) -> Option<&str> {
        self.autosave_error.as_deref()
    }

    fn write_copy(&self, path: &Path) -> Result<(), String> {
        let copy = Stored {
            version: VERSION,
            base: self.on_disk.clone(),
            written: now(),
            files: self
                .bus
                .committed()
                .canonical()
                .map_err(|e| e.to_string())?,
        };
        let bytes = serde_json::to_vec(&copy).map_err(|e| e.to_string())?;
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        package::write_atomic(path, &bytes).map_err(|e| e.to_string())
    }

    /// Looks for copies left by sessions that ended without saving. Called once, at open.
    pub(super) fn find_recovery(&mut self) {
        // A session that is not the only writer must not take the work of one that is running.
        if self.lock.is_none() && ProjectLock::is_held(&self.folder) {
            return;
        }
        let own = self.recovery_path();
        for path in copies(&self.folder) {
            if path == own {
                continue;
            }
            let problem = match read(&path) {
                Ok((copy, document)) => match document.digest() {
                    // Already what is in the file: nothing to restore.
                    Ok(digest) if digest == self.on_disk => {
                        let _ = remove_if_there(&path);
                        continue;
                    }
                    Ok(_) if copy.base == self.on_disk => {
                        if self.recovery.is_none() {
                            self.recovery = Some(Recovery {
                                path,
                                written: copy.written,
                                document,
                            });
                        }
                        continue;
                    }
                    Ok(_) => "the project has been saved differently since".to_owned(),
                    Err(e) => e.to_string(),
                },
                Err(e) => e,
            };
            // Kept under another name, so that it is reported once and never lost.
            let kept = path.with_extension("kept");
            let at = match std::fs::rename(&path, &kept) {
                Ok(()) => kept,
                Err(_) => path,
            };
            self.warnings.push(format!(
                "Cannot recover unsaved work from an earlier session: {problem}. Nothing was \
                 deleted; it is kept in {}",
                at.display()
            ));
        }
    }

    /// Unsaved work left by a session that stopped before saving.
    pub fn recoverable(&self) -> Option<&Recovery> {
        self.recovery.as_ref()
    }

    /// Makes the recovered document this session's document, unsaved: the project's files
    /// stay as they are until Save. Only possible before the session has changed anything.
    pub fn recover(&mut self) -> Result<(), SessionError> {
        if !self.bus.undo_stack().is_empty() || self.bus.open_label().is_some() {
            return Err(io("recovering unsaved work")(std::io::Error::other(
                "the project has been changed since it was opened",
            )));
        }
        let Some(found) = self.recovery.take() else {
            return Ok(());
        };
        let old_journal = self.journal.clone();
        let journal = old_journal.with_file_name(format!(
            "{}.jsonl",
            collet_core::IdSource::suffix(&mut RandomIds)
        ));
        let registry = self.bus.registry().clone();
        let sink = FileSink::create(&journal).map_err(io("creating the journal"))?;
        self.bus = Bus::new(registry, found.document)?.with_journal(Box::new(sink));
        self.journal = journal;
        self.autosaved = None;
        // The new copy is on disk before the old one goes.
        self.autosave();
        if self.autosaved.is_some() {
            remove_leftover(&found.path)?;
        }
        remove_if_there(&old_journal).map_err(io("removing the old journal"))
    }

    /// Throws the recovered work away.
    pub fn discard_recovery(&mut self) -> Result<(), SessionError> {
        match self.recovery.take() {
            Some(found) => remove_leftover(&found.path),
            None => Ok(()),
        }
    }

    /// True if the folder holds another session's recovery copy.
    pub(super) fn others_left_work(&self) -> bool {
        let own = self.recovery_path();
        copies(&self.folder).iter().any(|path| *path != own)
    }
}

/// Removes a copy and the journal of the session that wrote it.
fn remove_leftover(path: &Path) -> Result<(), SessionError> {
    if let (Some(work), Some(name)) = (path.parent().and_then(Path::parent), path.file_stem()) {
        let mut journal = work.join("journal").join(name);
        journal.set_extension("jsonl");
        remove_if_there(&journal).map_err(io("removing the recovered journal"))?;
    }
    remove_if_there(path).map_err(io("removing the recovery copy"))
}

pub(super) fn remove_if_there(path: &Path) -> std::io::Result<()> {
    match std::fs::remove_file(path) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn ages_read_as_words() {
        assert_eq!(super::age(5), "less than a minute ago");
        assert_eq!(super::age(60), "1 minute ago");
        assert_eq!(super::age(7_300), "2 hours ago");
        assert_eq!(super::age(200_000), "2 days ago");
    }
}
