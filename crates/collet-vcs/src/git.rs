//! [`VersionStore`] on libgit2.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use git2::{BranchType, ObjectType, Oid, Repository, RepositoryInitOptions, Sort};

use crate::merge::merge_files;
use crate::{
    Branch, Entry, EntryId, Files, MergeOutcome, MergePreview, NewEntry, Resolution, Result,
    Version, VersionError, VersionStore,
};

const DEFAULT_BRANCH: &str = "main";
const TRAILER: &str = "Actor: ";

impl From<git2::Error> for VersionError {
    fn from(error: git2::Error) -> Self {
        VersionError::Store(error.message().to_owned())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Layout {
    /// A bare repository in a folder of its own (`history/` of a package).
    Bare,
    /// The repository of a project folder (`.git`), kept in step with the entries.
    Project,
}

/// A history in a git repository. The repository is made when the first entry is written, so
/// opening and closing a project that is never edited changes no file.
pub struct Git2Store {
    folder: PathBuf,
    layout: Layout,
    repo: Option<Repository>,
}

impl Git2Store {
    /// The history kept in `folder` as a bare repository: the `history/` folder of a package.
    pub fn open_history(folder: &Path) -> Result<Self> {
        Self::open(folder, Layout::Bare)
    }

    /// The history kept in the git repository of a project folder, as ADR-0008 says for
    /// folders. The project's own files are not touched; only `.git` is written.
    pub fn open_project(folder: &Path) -> Result<Self> {
        Self::open(folder, Layout::Project)
    }

    fn open(folder: &Path, layout: Layout) -> Result<Self> {
        let git_dir = match layout {
            Layout::Bare => folder.to_owned(),
            Layout::Project => folder.join(".git"),
        };
        let repo = if git_dir.join("HEAD").is_file() {
            // A package keeps files only, so empty folders did not travel: make them again.
            for sub in ["objects", "refs/heads", "refs/tags"] {
                std::fs::create_dir_all(git_dir.join(sub))
                    .map_err(|e| VersionError::Store(e.to_string()))?;
            }
            Some(Repository::open(&git_dir)?)
        } else {
            None
        };
        Ok(Self {
            folder: folder.to_owned(),
            layout,
            repo,
        })
    }

    /// True if there is a repository with at least one entry.
    pub fn has_entries(&self) -> bool {
        self.head().ok().flatten().is_some()
    }

    fn repo(&self) -> Result<&Repository> {
        self.repo
            .as_ref()
            .ok_or_else(|| VersionError::Store("no repository".to_owned()))
    }

    fn ensure(&mut self) -> Result<()> {
        if self.repo.is_none() {
            let mut options = RepositoryInitOptions::new();
            options.initial_head(DEFAULT_BRANCH);
            options.bare(self.layout == Layout::Bare);
            options.mkpath(true);
            // No hook samples or templates from the machine: the repository is ours.
            options.external_template(false);
            self.repo = Some(Repository::init_opts(&self.folder, &options)?);
        }
        Ok(())
    }

    fn signature() -> Result<git2::Signature<'static>> {
        Ok(git2::Signature::now("Collet", "history@collet.invalid")?)
    }

    fn head_commit(&self) -> Result<Option<git2::Commit<'_>>> {
        let Some(repo) = &self.repo else {
            return Ok(None);
        };
        match repo.head() {
            Ok(head) => Ok(Some(head.peel_to_commit()?)),
            Err(e) if e.code() == git2::ErrorCode::UnbornBranch => Ok(None),
            Err(e) => Err(e.into()),
        }
    }

    fn commit_of(&self, id: &EntryId) -> Result<git2::Commit<'_>> {
        let repo = self
            .repo
            .as_ref()
            .ok_or_else(|| VersionError::Missing(format!("entry {}", id.0)))?;
        Oid::from_str(&id.0)
            .and_then(|oid| repo.find_commit(oid))
            .map_err(|_| VersionError::Missing(format!("entry {}", id.0)))
    }

    fn entry_of(commit: &git2::Commit<'_>) -> Entry {
        let message = commit.message().unwrap_or_default();
        let label = message.lines().next().unwrap_or_default().to_owned();
        let actor = message
            .lines()
            .find_map(|l| l.strip_prefix(TRAILER))
            .unwrap_or("user")
            .to_owned();
        Entry {
            id: EntryId(commit.id().to_string()),
            parents: commit
                .parent_ids()
                .map(|p| EntryId(p.to_string()))
                .collect(),
            label,
            actor,
            time: commit.time().seconds(),
        }
    }

    fn write_tree(repo: &Repository, files: &Files) -> Result<Oid> {
        fn build(repo: &Repository, items: &[(&str, &str)]) -> Result<Oid> {
            let mut builder = repo.treebuilder(None)?;
            let mut dirs: BTreeMap<&str, Vec<(&str, &str)>> = BTreeMap::new();
            for (name, text) in items {
                match name.split_once('/') {
                    None => {
                        let blob = repo.blob(text.as_bytes())?;
                        builder.insert(name, blob, 0o100_644)?;
                    }
                    Some((dir, rest)) => dirs.entry(dir).or_default().push((rest, text)),
                }
            }
            for (dir, inner) in dirs {
                let oid = build(repo, &inner)?;
                builder.insert(dir, oid, 0o040_000)?;
            }
            Ok(builder.write()?)
        }
        let items: Vec<(&str, &str)> = files
            .iter()
            .map(|(n, t)| (n.as_str(), t.as_str()))
            .collect();
        build(repo, &items)
    }

    fn read_tree(repo: &Repository, tree: &git2::Tree<'_>) -> Result<Files> {
        let mut files = Files::new();
        let mut failure = None;
        tree.walk(git2::TreeWalkMode::PreOrder, |dir, entry| {
            if entry.kind() == Some(ObjectType::Blob) {
                match repo.find_blob(entry.id()) {
                    Ok(blob) => {
                        let name = format!("{dir}{}", entry.name().unwrap_or_default());
                        files.insert(name, String::from_utf8_lossy(blob.content()).into_owned());
                    }
                    Err(e) => {
                        failure = Some(e);
                        return git2::TreeWalkResult::Abort;
                    }
                }
            }
            git2::TreeWalkResult::Ok
        })?;
        failure.map_or(Ok(files), |e| Err(e.into()))
    }

    /// Writes a commit holding `files` on the current branch with these parents.
    fn commit(&mut self, entry: &NewEntry, files: &Files, parents: &[Oid]) -> Result<EntryId> {
        let layout = self.layout;
        self.ensure()?;
        let repo = self.repo()?;
        let tree = repo.find_tree(Self::write_tree(repo, files)?)?;
        let parents: Vec<git2::Commit<'_>> = parents
            .iter()
            .map(|p| repo.find_commit(*p))
            .collect::<std::result::Result<_, _>>()?;
        let refs: Vec<&git2::Commit<'_>> = parents.iter().collect();
        let label = entry.label.replace(['\r', '\n'], " ");
        let label = if label.trim().is_empty() {
            "Edit"
        } else {
            label.trim()
        };
        let message = format!(
            "{label}\n\n{TRAILER}{}\n",
            entry.actor.replace(['\r', '\n'], " ")
        );
        let signature = Self::signature()?;
        let head = repo
            .head()
            .ok()
            .and_then(|h| h.name().ok().map(str::to_owned));
        // The first commit writes the unborn branch that HEAD names.
        let oid = repo.commit(
            Some(head.as_deref().unwrap_or("HEAD")),
            &signature,
            &signature,
            &message,
            &tree,
            &refs,
        )?;
        if layout == Layout::Project {
            let mut index = repo.index()?;
            index.read_tree(&tree)?;
            index.write()?;
        }
        Ok(EntryId(oid.to_string()))
    }

    fn current_ref(&self) -> Result<String> {
        let repo = self
            .repo
            .as_ref()
            .ok_or_else(|| VersionError::Missing("branch".to_owned()))?;
        let head = repo.find_reference("HEAD")?;
        Ok(head
            .symbolic_target()?
            .unwrap_or("refs/heads/main")
            .to_owned())
    }

    /// The name of the branch the project is on.
    pub fn current_branch(&self) -> Result<String> {
        Ok(self
            .repo
            .as_ref()
            .map(|_| self.current_ref())
            .transpose()?
            .map_or_else(
                || DEFAULT_BRANCH.to_owned(),
                |r| r.trim_start_matches("refs/heads/").to_owned(),
            ))
    }

    fn branch_commit(&self, name: &str) -> Result<git2::Commit<'_>> {
        let repo = self
            .repo
            .as_ref()
            .ok_or_else(|| VersionError::Missing(format!("branch {name}")))?;
        repo.find_branch(name, BranchType::Local)
            .and_then(|b| b.get().peel_to_commit())
            .map_err(|_| VersionError::Missing(format!("branch {name}")))
    }
}

impl Git2Store {
    /// Points the current branch at `to`. Only for taking a merge back with undo, and putting
    /// it in again with redo (ADR-0021); the entries left behind stay in the repository.
    pub fn move_head(&mut self, to: &EntryId) -> Result<()> {
        let reference = self.current_ref()?;
        let oid = Oid::from_str(&to.0)?;
        self.ensure()?;
        let repo = self.repo()?;
        repo.reference(&reference, oid, true, "undo or redo of a merge")?;
        if self.layout == Layout::Project {
            let mut index = repo.index()?;
            index.read_tree(&repo.find_commit(oid)?.tree()?)?;
            index.write()?;
        }
        Ok(())
    }

    /// True if `entry` is `ancestor` or comes after it.
    pub fn follows(&mut self, entry: &EntryId, ancestor: &EntryId) -> Result<bool> {
        let (entry, ancestor) = (Oid::from_str(&entry.0)?, Oid::from_str(&ancestor.0)?);
        self.ensure()?;
        Ok(entry == ancestor || self.repo()?.graph_descendant_of(entry, ancestor)?)
    }
}

/// The commits a merge works on.
struct MergeSides {
    ours: Oid,
    theirs: Oid,
    base: Option<Oid>,
}

impl Git2Store {
    /// The current head, the head of `other` and their common ancestor; `None` if `other` has
    /// nothing new.
    fn merge_sides(&mut self, other: &str) -> Result<Option<MergeSides>> {
        let theirs = self.branch_commit(other)?.id();
        let ours = self
            .head_commit()?
            .ok_or_else(|| VersionError::Missing("entry to merge into".to_owned()))?
            .id();
        self.ensure()?;
        let base = self.repo()?.merge_base(ours, theirs).ok();
        let new = ours != theirs && base != Some(theirs);
        Ok(new.then_some(MergeSides { ours, theirs, base }))
    }
}

impl VersionStore for Git2Store {
    fn record(&mut self, entry: &NewEntry, files: &Files) -> Result<EntryId> {
        let parent: Vec<Oid> = self.head_commit()?.map(|c| c.id()).into_iter().collect();
        self.commit(entry, files, &parent)
    }

    fn squash(&mut self, count: usize, entry: &NewEntry, files: &Files) -> Result<Option<EntryId>> {
        if count == 0 {
            return Ok(None);
        }
        let current = self.current_ref().ok();
        let Some(repo) = &self.repo else {
            return Ok(None);
        };
        // Everything another reference points at stays an entry of its own.
        let mut pinned = BTreeSet::new();
        for reference in repo.references()? {
            let reference = reference?;
            if reference.name().ok() == current.as_deref() {
                continue;
            }
            if let Ok(commit) = reference.peel_to_commit() {
                pinned.insert(commit.id());
            }
        }
        let below: Vec<Oid> = {
            let mut commit = match self.head_commit()? {
                Some(c) => c,
                None => return Ok(None),
            };
            for step in 0..count {
                if commit.parent_count() > 1 || pinned.contains(&commit.id()) {
                    return Ok(None);
                }
                if step + 1 < count {
                    match commit.parent(0) {
                        Ok(p) => commit = p,
                        Err(_) => return Ok(None),
                    }
                }
            }
            commit.parent_ids().collect()
        };
        let reference = self.current_ref()?;
        let id = self.commit_detached(entry, files, &below)?;
        self.ensure()?;
        let repo = self.repo()?;
        repo.reference(&reference, Oid::from_str(&id.0)?, true, "squash")?;
        if self.layout == Layout::Project {
            let mut index = repo.index()?;
            index.read_tree(&repo.find_commit(Oid::from_str(&id.0)?)?.tree()?)?;
            index.write()?;
        }
        Ok(Some(id))
    }

    fn head(&self) -> Result<Option<EntryId>> {
        Ok(self.head_commit()?.map(|c| EntryId(c.id().to_string())))
    }

    fn log(&self, limit: usize) -> Result<Vec<Entry>> {
        let (Some(repo), Some(head)) = (&self.repo, self.head_commit()?) else {
            return Ok(Vec::new());
        };
        let mut walk = repo.revwalk()?;
        walk.set_sorting(Sort::TOPOLOGICAL)?;
        walk.push(head.id())?;
        let mut entries = Vec::new();
        for oid in walk.take(limit) {
            entries.push(Self::entry_of(&repo.find_commit(oid?)?));
        }
        Ok(entries)
    }

    fn files_at(&self, entry: &EntryId) -> Result<Files> {
        let commit = self.commit_of(entry)?;
        match &self.repo {
            Some(repo) => Self::read_tree(repo, &commit.tree()?),
            None => Ok(Files::new()),
        }
    }

    fn name_version(&mut self, entry: &EntryId, name: &str, note: &str) -> Result<()> {
        let name = name.trim();
        if name.is_empty() {
            return Err(VersionError::BadName(name.to_owned()));
        }
        if self.versions()?.iter().any(|v| v.name == name) {
            return Err(VersionError::Exists(name.to_owned()));
        }
        let number = self.versions()?.len() + 1;
        let target = self.commit_of(entry)?.id();
        let signature = Self::signature()?;
        self.ensure()?;
        let repo = self.repo()?;
        let commit = repo.find_object(target, None)?;
        let message = format!("{}\n\n{note}\n", name.replace(['\r', '\n'], " "));
        let mut tag = format!("v{number}");
        while repo.find_reference(&format!("refs/tags/{tag}")).is_ok() {
            tag.push('x');
        }
        repo.tag(&tag, &commit, &signature, &message, false)?;
        Ok(())
    }

    fn versions(&self) -> Result<Vec<Version>> {
        let Some(repo) = &self.repo else {
            return Ok(Vec::new());
        };
        let mut found = Vec::new();
        for reference in repo.references_glob("refs/tags/*")? {
            let reference = reference?;
            let Some(target) = reference.target() else {
                continue;
            };
            let Ok(tag) = repo.find_tag(target) else {
                continue;
            };
            let message = tag.message().ok().flatten().unwrap_or_default();
            let (name, note) = message.split_once("\n\n").unwrap_or((message, ""));
            // Tags are called v1, v2, ... in the order they were made.
            let number: u64 = reference
                .shorthand()
                .ok()
                .map(|n| n.trim_start_matches('v').trim_end_matches('x'))
                .and_then(|n| n.parse().ok())
                .unwrap_or(0);
            found.push((
                number,
                Version {
                    name: name.trim().to_owned(),
                    note: note.trim().to_owned(),
                    entry: EntryId(tag.target_id().to_string()),
                    time: tag.tagger().map_or(0, |t| t.when().seconds()),
                },
            ));
        }
        found.sort_by_key(|(number, _)| *number);
        Ok(found.into_iter().map(|(_, v)| v).collect())
    }

    fn restore(&mut self, entry: &EntryId, actor: &str) -> Result<EntryId> {
        let files = self.files_at(entry)?;
        let label = format!("Restore: {}", Self::entry_of(&self.commit_of(entry)?).label);
        self.record(&NewEntry::new(label, actor), &files)
    }

    fn branches(&self) -> Result<Vec<Branch>> {
        let Some(repo) = &self.repo else {
            return Ok(Vec::new());
        };
        let current = self.current_branch()?;
        let mut found = Vec::new();
        for branch in repo.branches(Some(BranchType::Local))? {
            let (branch, _) = branch?;
            let name = branch.name()?.unwrap_or_default().to_owned();
            let head = branch.get().peel_to_commit()?.id().to_string();
            found.push(Branch {
                current: name == current,
                name,
                head: EntryId(head),
            });
        }
        found.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(found)
    }

    fn create_branch(&mut self, name: &str, from: Option<&EntryId>) -> Result<()> {
        if !git2::Branch::name_is_valid(name)? {
            return Err(VersionError::BadName(name.to_owned()));
        }
        let target = match from {
            Some(id) => self.commit_of(id)?.id(),
            None => self
                .head_commit()?
                .ok_or_else(|| VersionError::Missing("entry to branch from".to_owned()))?
                .id(),
        };
        self.ensure()?;
        let repo = self.repo()?;
        if repo.find_branch(name, BranchType::Local).is_ok() {
            return Err(VersionError::Exists(name.to_owned()));
        }
        repo.branch(name, &repo.find_commit(target)?, false)?;
        Ok(())
    }

    fn delete_branch(&mut self, name: &str) -> Result<()> {
        if name == self.current_branch()? {
            return Err(VersionError::Store(format!(
                "{name} is the branch the project is on; switch to another first"
            )));
        }
        self.branch_commit(name)?;
        self.ensure()?;
        self.repo()?
            .find_branch(name, BranchType::Local)?
            .delete()?;
        Ok(())
    }

    fn switch_branch(&mut self, name: &str) -> Result<Files> {
        let head = self.branch_commit(name)?.id();
        let layout = self.layout;
        self.ensure()?;
        let repo = self.repo()?;
        repo.set_head(&format!("refs/heads/{name}"))?;
        let tree = repo.find_commit(head)?.tree()?;
        if layout == Layout::Project {
            let mut index = repo.index()?;
            index.read_tree(&tree)?;
            index.write()?;
        }
        Self::read_tree(repo, &tree)
    }

    fn preview_merge(&mut self, other: &str, resolutions: &[Resolution]) -> Result<MergePreview> {
        let Some(MergeSides { ours, theirs, base }) = self.merge_sides(other)? else {
            return Ok(MergePreview::UpToDate);
        };
        let repo = self.repo()?;
        let files_of =
            |oid: Oid| -> Result<Files> { Self::read_tree(repo, &repo.find_commit(oid)?.tree()?) };
        let (our_files, their_files) = (files_of(ours)?, files_of(theirs)?);
        let (merged, conflicts) = if base == Some(ours) {
            (their_files.clone(), Vec::new())
        } else {
            let base = base.map(files_of).transpose()?.unwrap_or_default();
            let conflicts = merge_files(&base, &our_files, &their_files, &[]).conflicts;
            let merged = merge_files(&base, &our_files, &their_files, resolutions).files;
            (merged, conflicts)
        };
        Ok(MergePreview::Ready {
            ours: our_files,
            theirs: their_files,
            merged,
            conflicts,
        })
    }

    fn merge_branch(
        &mut self,
        other: &str,
        actor: &str,
        resolutions: &[Resolution],
    ) -> Result<MergeOutcome> {
        let Some(sides) = self.merge_sides(other)? else {
            return Ok(MergeOutcome::UpToDate);
        };
        let MergeSides { ours, theirs, base } = sides;
        let repo = self.repo()?;
        let files_of =
            |oid: Oid| -> Result<Files> { Self::read_tree(repo, &repo.find_commit(oid)?.tree()?) };
        if base == Some(ours) {
            let reference = self.current_ref()?;
            repo.reference(&reference, theirs, true, "fast-forward")?;
            return Ok(MergeOutcome::Merged {
                entry: EntryId(theirs.to_string()),
                files: files_of(theirs)?,
            });
        }
        let base_files = base.map(files_of).transpose()?.unwrap_or_default();
        let merged = merge_files(
            &base_files,
            &files_of(ours)?,
            &files_of(theirs)?,
            resolutions,
        );
        if !merged.conflicts.is_empty() {
            return Ok(MergeOutcome::Conflicts(merged.conflicts));
        }
        let entry = self.commit(
            &NewEntry::new(format!("Merge {other}"), actor),
            &merged.files,
            &[ours, theirs],
        )?;
        Ok(MergeOutcome::Merged {
            entry,
            files: merged.files,
        })
    }
}

impl Git2Store {
    /// A commit that is not (yet) on a branch: `parents` as given, no reference updated.
    fn commit_detached(
        &mut self,
        entry: &NewEntry,
        files: &Files,
        parents: &[Oid],
    ) -> Result<EntryId> {
        self.ensure()?;
        let repo = self.repo()?;
        let tree = repo.find_tree(Self::write_tree(repo, files)?)?;
        let parents: Vec<git2::Commit<'_>> = parents
            .iter()
            .map(|p| repo.find_commit(*p))
            .collect::<std::result::Result<_, _>>()?;
        let refs: Vec<&git2::Commit<'_>> = parents.iter().collect();
        let label = entry.label.replace(['\r', '\n'], " ");
        let message = format!(
            "{}\n\n{TRAILER}{}\n",
            label.trim(),
            entry.actor.replace(['\r', '\n'], " ")
        );
        let signature = Self::signature()?;
        let oid = repo.commit(None, &signature, &signature, &message, &tree, &refs)?;
        Ok(EntryId(oid.to_string()))
    }
}
