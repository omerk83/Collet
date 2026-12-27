//! What the Versions panel asks of a session: restore, switch and merge (which put a whole
//! project into the document through `document.replace`), naming, branches and comparing.

use collet_commands::Actor;
use collet_doc::{MemFiles, load};
use collet_vcs::{
    Branch, Entry, EntryId, Files, MergeOutcome, MergePreview, Resolution, Version, VersionError,
    VersionStore,
};
use serde_json::json;

use super::{Session, SessionError};
use crate::compare::{Comparison, diff_projects, overlay};
use crate::merge_view::{MergeScreen, MergeSide, describe};
use crate::modeling::{DisplayBody, Modeler};

/// What a merge did, for the panel.
#[derive(Debug, Clone, PartialEq)]
pub enum MergeReport {
    /// The other branch had nothing new.
    UpToDate,
    /// Merged. `failing` is how many features no longer build in the result; undo is not
    /// offered for a merge, restore an earlier version if the result is not wanted.
    Merged {
        /// Features whose status is an error after the merge.
        failing: usize,
    },
    /// Conflicts to settle (each by [`Resolution`]) before merging again.
    Conflicts(Vec<collet_vcs::Conflict>),
}

fn history_of(
    session: &Session,
) -> Result<&collet_vcs::History<collet_vcs::Git2Store>, SessionError> {
    session
        .history()
        .ok_or_else(|| VersionError::Store("the history is not open".into()).into())
}

/// The features of a rebuild report that do not build.
fn failing_in(report: &serde_json::Value) -> usize {
    report["parts"]
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|p| p["features"].as_array().into_iter().flatten())
        .filter(|f| f["status"] == "error")
        .count()
}

fn project_of(files: Files) -> Result<collet_doc::Project, SessionError> {
    Ok(load(&MemFiles { files })?.project)
}

impl Session {
    /// The newest `limit` entries of the current branch, newest first.
    pub fn log(&self, limit: usize) -> Result<Vec<Entry>, SessionError> {
        Ok(history_of(self)?.store()?.log(limit)?)
    }

    /// The named versions, oldest first.
    pub fn versions(&self) -> Result<Vec<Version>, SessionError> {
        Ok(history_of(self)?.store()?.versions()?)
    }

    /// The branches.
    pub fn branches(&self) -> Result<Vec<Branch>, SessionError> {
        Ok(history_of(self)?.store()?.branches()?)
    }

    /// Names an entry (not changing the document).
    pub fn name_version(
        &mut self,
        entry: &EntryId,
        name: &str,
        note: &str,
    ) -> Result<(), SessionError> {
        Ok(history_of(self)?.store()?.name_version(entry, name, note)?)
    }

    /// Makes a branch at `from` (the head if `None`) without switching to it.
    pub fn create_branch(
        &mut self,
        name: &str,
        from: Option<&EntryId>,
    ) -> Result<(), SessionError> {
        Ok(history_of(self)?.store()?.create_branch(name, from)?)
    }

    /// Removes branch `name` and what only it held. The document is not touched.
    pub fn delete_branch(&mut self, name: &str) -> Result<(), SessionError> {
        history_of(self)?.store()?.delete_branch(name)?;
        // As in [`Session::commit_to_branch`].
        self.write_package()
    }

    /// Keeps `proposal` (a working copy, for example [`Session::working_snapshot`] with a
    /// transaction open) as one history entry on a new branch `name`, without changing the
    /// document. An unattended agent run ends this way; the person merges the branch.
    pub fn commit_to_branch(
        &mut self,
        name: &str,
        label: &str,
        proposal: &collet_commands::Snapshot,
    ) -> Result<(), SessionError> {
        let history = self
            .history
            .as_mut()
            .ok_or_else(|| VersionError::Store("the history is not open".into()))?;
        history.on_new_branch(name, label, Actor::Agent, proposal)?;
        // A package's history lives in its working copy, which goes when the session ends
        // with nothing unsaved: the branch has to be in the file.
        self.write_package()?;
        Ok(())
    }

    /// Puts `files` into the document as one undo step called `label`, through
    /// `document.replace`.
    fn replace_document(&mut self, label: &str, files: Files) -> Result<(), SessionError> {
        self.bus.begin(Actor::User, label)?;
        let done = self.bus.execute(
            collet_commands::builtin::DOCUMENT_REPLACE,
            json!({ "files": files }),
        );
        if let Err(e) = done {
            let _ = self.bus.abort();
            return Err(e.into());
        }
        self.bus.commit()?;
        if let Some(history) = &mut self.history {
            history.rewound();
        }
        self.autosave();
        Ok(())
    }

    /// Restores the project as it was at `entry`: the document becomes that, as one undo step,
    /// and the history gets a new entry with that state. Nothing is deleted.
    pub fn restore_version(&mut self, entry: &EntryId) -> Result<(), SessionError> {
        let (files, label) = {
            let store = history_of(self)?.store()?;
            let label = store
                .log(usize::MAX)?
                .into_iter()
                .find(|e| &e.id == entry)
                .map(|e| e.label);
            // A version on another branch is known by its name.
            let label = match label {
                Some(label) => Some(label),
                None => store
                    .versions()?
                    .into_iter()
                    .find(|v| &v.entry == entry)
                    .map(|v| v.name),
            };
            (store.files_at(entry)?, label.unwrap_or_default())
        };
        self.replace_document(&format!("Restore {label}"), files)?;
        history_of(self)?.store()?.restore(entry, "user")?;
        Ok(())
    }

    /// Makes the document what branch `name` holds, as one undo step called `label`, staying
    /// on the current branch (taking one of the agent's concepts).
    pub fn take_branch(&mut self, name: &str, label: &str) -> Result<(), SessionError> {
        let (files, head) = {
            let store = history_of(self)?.store()?;
            let head = store
                .branches()?
                .into_iter()
                .find(|b| b.name == name)
                .ok_or_else(|| VersionError::Missing(format!("branch `{name}`")))?
                .head;
            (store.files_at(&head)?, head)
        };
        self.replace_document(label, files)?;
        history_of(self)?.store()?.restore(&head, "user")?;
        Ok(())
    }

    /// Switches to branch `name`: the document becomes the branch's newest state (one undo
    /// step). Uncommitted work does not exist (every step is an entry), so nothing is lost.
    pub fn switch_branch(&mut self, name: &str) -> Result<(), SessionError> {
        let files = {
            let store = history_of(self)?.store()?;
            let head = store
                .branches()?
                .into_iter()
                .find(|b| b.name == name)
                .ok_or_else(|| VersionError::Missing(format!("branch `{name}`")))?
                .head;
            store.files_at(&head)?
        };
        self.replace_document(&format!("Switch to {name}"), files)?;
        history_of(self)?.store()?.switch_branch(name)?;
        Ok(())
    }

    /// Merges branch `other` into the current one. A clean merge puts the result into the
    /// document and rebuilds to count the features that no longer build.
    pub fn merge_branch(
        &mut self,
        other: &str,
        resolutions: &[Resolution],
    ) -> Result<MergeReport, SessionError> {
        let (before, outcome) = {
            let mut store = history_of(self)?.store()?;
            let before = store.head()?;
            (before, store.merge_branch(other, "user", resolutions)?)
        };
        match outcome {
            MergeOutcome::UpToDate => Ok(MergeReport::UpToDate),
            MergeOutcome::Conflicts(conflicts) => Ok(MergeReport::Conflicts(conflicts)),
            MergeOutcome::Merged { files, entry } => {
                self.replace_document(&format!("Merge {other}"), files)?;
                let depth = self.bus.undo_stack().len();
                if let (Some(history), Some(before)) = (&mut self.history, before) {
                    history.merged(depth, before, entry);
                }
                let report = self.rebuild();
                Ok(MergeReport::Merged {
                    failing: failing_in(&report),
                })
            }
        }
    }

    /// Builds `project` as it would open: its bodies and how many features fail.
    fn build_project(&mut self, project: collet_doc::Project) -> (Vec<DisplayBody>, usize) {
        let snapshot = collet_commands::Snapshot::new(project);
        let states = self.modeler.rebuild(&snapshot);
        let mut bodies = self.modeler.display(&states);
        Modeler::apply_looks(&mut bodies, &snapshot.project);
        let failing = failing_in(&self.modeler.report(&snapshot, &states));
        (bodies, failing)
    }

    /// What merging `other` with these choices would give, without doing it: the current
    /// project, the other branch's and the merged one, each built. `None` if the other branch
    /// has nothing new.
    pub fn preview_merge(
        &mut self,
        other: &str,
        resolutions: &[Resolution],
    ) -> Result<Option<MergeScreen>, SessionError> {
        let preview = history_of(self)?
            .store()?
            .preview_merge(other, resolutions)?;
        let MergePreview::Ready {
            ours,
            theirs,
            merged,
            conflicts,
        } = preview
        else {
            return Ok(None);
        };
        let conflicts = describe(conflicts, &ours, &theirs);
        let mine = project_of(ours)?;
        let (mine_bodies, mine_failing) = self.build_project(mine.clone());
        let mut side = |files: Files| -> Result<MergeSide, String> {
            let project = project_of(files).map_err(|e| e.to_string())?;
            let changes = diff_projects(&mine, &project);
            let (after, failing) = self.build_project(project);
            let (bodies, counts) = overlay(mine_bodies.clone(), after);
            Ok(MergeSide {
                comparison: Comparison {
                    changes,
                    bodies,
                    counts,
                },
                failing,
            })
        };
        let theirs = side(theirs);
        let merged = side(merged);
        Ok(Some(MergeScreen {
            conflicts,
            mine: MergeSide {
                comparison: Comparison {
                    changes: Vec::new(),
                    bodies: mine_bodies,
                    counts: (0, 0, 0),
                },
                failing: mine_failing,
            },
            theirs,
            merged,
        }))
    }

    /// Compares two entries: the list of changes and the overlay bodies (`new` drawn, what
    /// only `old` has added in red).
    pub fn compare(&mut self, old: &EntryId, new: &EntryId) -> Result<Comparison, SessionError> {
        let (old_files, new_files) = {
            let store = history_of(self)?.store()?;
            (store.files_at(old)?, store.files_at(new)?)
        };
        let (old, new) = (project_of(old_files)?, project_of(new_files)?);
        let changes = diff_projects(&old, &new);
        let (before, _) = self.build_project(old);
        let (after, _) = self.build_project(new);
        let (bodies, counts) = overlay(before, after);
        Ok(Comparison {
            changes,
            bodies,
            counts,
        })
    }
}
