//! The version history of an open project (ADR-0008, ADR-0021): what the session records.
//!
//! Every committed undo step is one entry, written by [`collet_vcs::History`] on its own
//! thread; a folded run of steps is squashed into one; undo and redo record nothing (the next
//! step records the state it leaves). The first entry of a project that has none holds the
//! state the session opened with, so the history starts at the beginning.

use std::path::Path;

use collet_commands::{Actor, Snapshot};
use collet_doc::{MemFiles, save};
use collet_vcs::{EntryId, Files, Git2Store, History, NewEntry, VersionError, VersionStore as _};

/// The history of one session.
pub(crate) struct SessionHistory {
    pub(crate) store: History<Git2Store>,
    /// The state the session opened with, until it is written as the first entry.
    base: Option<Snapshot>,
    /// How many of the newest entries come from consecutive commits, so that a fold of that
    /// many steps is a squash of that many entries.
    foldable: usize,
    /// The merges of this session, for undo and redo to take back and put in again.
    merges: Vec<MergeStep>,
    /// The agent's provider and model, for the `Actor` trailer of its entries.
    pub(crate) agent: Option<String>,
}

/// A merge as one step of the undo stack.
struct MergeStep {
    /// The length of the undo stack just after the merge.
    depth: usize,
    branch: String,
    /// The head of the branch before and after the merge.
    before: EntryId,
    after: EntryId,
    /// While the merge is undone: the head the branch had then.
    undone: Option<EntryId>,
}

/// The files of a snapshot as the history stores them: the project, not the working state.
pub(crate) fn files_of(snapshot: &Snapshot) -> Files {
    let mut files = MemFiles::default();
    // A project that cannot be saved cannot be committed either; the entry is then empty.
    let _ = save(&snapshot.project, &mut files);
    files.files
}

fn actor_name(actor: Actor, agent: Option<&str>) -> String {
    match actor {
        Actor::User => "user".to_owned(),
        Actor::Agent => agent.map_or_else(|| "agent".to_owned(), |a| format!("agent:{a}")),
        Actor::Cli => "cli".to_owned(),
        Actor::Script => "script".to_owned(),
        Actor::Plugin => "plugin".to_owned(),
    }
}

impl SessionHistory {
    /// The history of the project in `folder`: the `history/` folder inside it for a package's
    /// working copy, the folder's own git repository otherwise. Nothing is written until the
    /// first entry.
    pub(crate) fn open(
        folder: &Path,
        package: bool,
        start: &Snapshot,
    ) -> Result<Self, VersionError> {
        let store = if package {
            Git2Store::open_history(&folder.join(collet_vcs_dir()))?
        } else {
            Git2Store::open_project(folder)?
        };
        let base = (!store.has_entries()).then(|| start.clone());
        Ok(Self {
            store: History::new(store),
            base,
            foldable: 0,
            merges: Vec::new(),
            agent: None,
        })
    }

    fn write_base(&mut self) -> Result<(), VersionError> {
        if let Some(base) = self.base.take() {
            self.store
                .record_with(NewEntry::new("Start", "user"), move || files_of(&base))?;
        }
        Ok(())
    }

    /// A step was committed.
    pub(crate) fn recorded(
        &mut self,
        label: &str,
        actor: Actor,
        after: &Snapshot,
    ) -> Result<(), VersionError> {
        self.write_base()?;
        let after = after.clone();
        let entry = NewEntry::new(label, actor_name(actor, self.agent.as_deref()));
        self.store.record_with(entry, move || files_of(&after))?;
        self.foldable += 1;
        Ok(())
    }

    /// Records `after` as one entry on a new branch `name` that starts at the current
    /// branch's newest entry, and stays on the current branch. The document, the undo
    /// history and the project's files are not touched.
    pub(crate) fn on_new_branch(
        &mut self,
        name: &str,
        label: &str,
        actor: Actor,
        after: &Snapshot,
    ) -> Result<(), VersionError> {
        self.write_base()?;
        let entry = NewEntry::new(label, actor_name(actor, self.agent.as_deref()));
        let mut store = self.store.store()?;
        let current = store.current_branch()?;
        store.create_branch(name, None)?;
        store.switch_branch(name)?;
        let recorded = store.record(&entry, &files_of(after));
        store.switch_branch(&current)?;
        recorded.map(|_| ())
    }

    /// The newest `count` steps were folded into one.
    pub(crate) fn folded(
        &mut self,
        count: usize,
        label: &str,
        actor: Actor,
        after: &Snapshot,
    ) -> Result<(), VersionError> {
        if self.foldable < count {
            self.foldable = 0;
            return Ok(());
        }
        let after = after.clone();
        let entry = NewEntry::new(label, actor_name(actor, self.agent.as_deref()));
        self.store
            .squash_with(count, entry, move || files_of(&after))?;
        self.foldable = self.foldable - count + 1;
        Ok(())
    }

    /// A merge took `branch` from `before` to `after` and is now step `depth` of the undo
    /// stack.
    pub(crate) fn merged(&mut self, depth: usize, before: EntryId, after: EntryId) {
        if let Ok(branch) = self.store.store().and_then(|s| s.current_branch()) {
            self.merges.retain(|m| m.depth < depth);
            self.merges.push(MergeStep {
                depth,
                branch,
                before,
                after,
                undone: None,
            });
        }
    }

    /// Undo or redo left the undo stack `depth` long. Undoing a merge moves the branch back
    /// to where it was, so that the other branch can be merged again (#304); redo puts it
    /// back.
    pub(crate) fn follow_undo(&mut self, depth: usize) -> Result<(), VersionError> {
        if self.merges.is_empty() {
            return Ok(());
        }
        let mut store = self.store.store()?;
        let branch = store.current_branch()?;
        for merge in self.merges.iter_mut().filter(|m| m.branch == branch) {
            let Some(head) = store.head()? else {
                break;
            };
            if depth + 1 == merge.depth && merge.undone.is_none() {
                if store.follows(&head, &merge.after)? {
                    store.move_head(&merge.before)?;
                    merge.undone = Some(head);
                }
            } else if depth == merge.depth
                && head == merge.before
                && let Some(undone) = merge.undone.take()
            {
                store.move_head(&undone)?;
            }
        }
        Ok(())
    }

    /// Undo or redo happened: the newest entries no longer line up with the undo stack.
    pub(crate) fn rewound(&mut self) {
        self.foldable = 0;
    }
}

fn collet_vcs_dir() -> &'static str {
    crate::package::HISTORY
}
