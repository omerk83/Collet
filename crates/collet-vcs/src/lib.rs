//! Version history of a project (ADR-0008, ADR-0021).
//!
//! [`VersionStore`] is what the application sees: entries (one per committed edit, per accepted
//! agent turn and per restore), named versions, branches and the data-level merge. [`Git2Store`]
//! keeps them in a git repository through libgit2. [`History`] wraps a store so that entries are
//! written on a worker thread and never stall a frame. Git vocabulary stays inside this crate.

mod copy;
mod git;
mod merge;
mod worker;

use std::collections::BTreeMap;

pub use copy::{Kept, copy_history};
pub use git::Git2Store;
pub use merge::{Conflict, Merged, Resolution, merge_files};
pub use worker::History;

/// A project as the history sees it: file name to text, names with `/` as in the package.
pub type Files = BTreeMap<String, String>;

/// Which side of a merge.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    /// The branch that is merged into (the current one).
    Ours,
    /// The branch that is merged in.
    Theirs,
}

/// The identity of one history entry.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct EntryId(pub String);

/// What is recorded with an entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewEntry {
    /// What happened, as the undo list says it (`Extrude1`, `Agent: make it 5 mm longer`).
    pub label: String,
    /// Who did it: `user`, `agent:<provider>/<model>`, `plugin:<id>`, `script`, `cli`.
    pub actor: String,
}

impl NewEntry {
    /// An entry with this label by this actor.
    pub fn new(label: impl Into<String>, actor: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            actor: actor.into(),
        }
    }
}

/// One entry of the history.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// Its identity.
    pub id: EntryId,
    /// The entries it follows: none for the first, two for a merge.
    pub parents: Vec<EntryId>,
    /// What happened.
    pub label: String,
    /// Who did it.
    pub actor: String,
    /// When, in seconds since 1970-01-01 UTC.
    pub time: i64,
}

/// A named version: a name and a note on one entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Version {
    /// The name the user gave.
    pub name: String,
    /// A free note, may be empty.
    pub note: String,
    /// The entry it names.
    pub entry: EntryId,
    /// When it was named.
    pub time: i64,
}

/// A branch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Branch {
    /// Its name.
    pub name: String,
    /// Its newest entry.
    pub head: EntryId,
    /// True for the branch the project is on.
    pub current: bool,
}

/// What a merge did.
#[derive(Debug, Clone, PartialEq)]
pub enum MergeOutcome {
    /// The other branch has nothing the current one lacks.
    UpToDate,
    /// The merge went through; `entry` is the new head and `files` the project now.
    Merged {
        /// The new head of the current branch.
        entry: EntryId,
        /// The project after the merge.
        files: Files,
    },
    /// Both sides changed the same thing differently. Nothing was recorded; settle each
    /// conflict with a [`Resolution`] and merge again.
    Conflicts(Vec<Conflict>),
}

/// What a merge would do, before it is done (the merge screen).
#[derive(Debug, Clone, PartialEq)]
pub enum MergePreview {
    /// The other branch has nothing the current one lacks.
    UpToDate,
    /// What the merge would be made of.
    Ready {
        /// The project on the current branch.
        ours: Files,
        /// The project on the branch merged in.
        theirs: Files,
        /// The project the merge would make with the given resolutions. Where a conflict has
        /// none, this holds our side.
        merged: Files,
        /// Every conflict, whether a resolution settles it or not.
        conflicts: Vec<Conflict>,
    },
}

/// Why a history operation failed.
#[derive(Debug, thiserror::Error)]
pub enum VersionError {
    /// The repository could not be read or written.
    #[error("history: {0}")]
    Store(String),
    /// There is no such entry, version or branch.
    #[error("history has no {0}")]
    Missing(String),
    /// The name cannot be used for a branch.
    #[error("`{0}` cannot be used as a branch name")]
    BadName(String),
    /// The name is already taken.
    #[error("`{0}` already exists")]
    Exists(String),
    /// The history thread has stopped.
    #[error("the history writer has stopped")]
    Stopped,
}

/// The result of a history operation.
pub type Result<T> = std::result::Result<T, VersionError>;

/// A project's history. Nothing here changes or deletes an entry that exists, except
/// [`VersionStore::squash`] on the newest entries when nothing refers to them.
pub trait VersionStore {
    /// Adds an entry holding `files` after the current branch's head.
    fn record(&mut self, entry: &NewEntry, files: &Files) -> Result<EntryId>;

    /// Replaces the newest `count` entries of the current branch by one holding `files`, so a
    /// folded run of steps is one entry (R5-9). Returns `None`, changing nothing, if there are
    /// fewer than `count` entries, one of them is a merge or has a version or another branch
    /// pointing at it.
    fn squash(&mut self, count: usize, entry: &NewEntry, files: &Files) -> Result<Option<EntryId>>;

    /// The newest entry of the current branch; `None` while the history is empty.
    fn head(&self) -> Result<Option<EntryId>>;

    /// The newest `limit` entries of the current branch, newest first.
    fn log(&self, limit: usize) -> Result<Vec<Entry>>;

    /// The project as it was at an entry.
    fn files_at(&self, entry: &EntryId) -> Result<Files>;

    /// Names an entry. The name must be new.
    fn name_version(&mut self, entry: &EntryId, name: &str, note: &str) -> Result<()>;

    /// Every named version, oldest first.
    fn versions(&self) -> Result<Vec<Version>>;

    /// Records a new entry with the files of `entry`. History is not rewritten.
    fn restore(&mut self, entry: &EntryId, actor: &str) -> Result<EntryId>;

    /// Every branch, by name.
    fn branches(&self) -> Result<Vec<Branch>>;

    /// Makes a branch at `from` (the head if `None`). Does not switch to it.
    fn create_branch(&mut self, name: &str, from: Option<&EntryId>) -> Result<()>;

    /// Removes branch `name`, which must not be the current one. Entries that only it held
    /// can no longer be reached, except through a named version.
    fn delete_branch(&mut self, name: &str) -> Result<()>;

    /// Makes `name` the current branch and returns the project as it is there.
    fn switch_branch(&mut self, name: &str) -> Result<Files>;

    /// What [`VersionStore::merge_branch`] would do. Records and changes nothing.
    fn preview_merge(&mut self, other: &str, resolutions: &[Resolution]) -> Result<MergePreview>;

    /// Merges branch `other` into the current one, three-way, at data level (ADR-0021).
    fn merge_branch(
        &mut self,
        other: &str,
        actor: &str,
        resolutions: &[Resolution],
    ) -> Result<MergeOutcome>;
}
