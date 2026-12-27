//! Saving, saving as, and the folders a save copies or removes.

use super::*;

impl Session {
    /// Writes the committed document to the project folder. Only changed files are touched.
    /// The folder of a part that this session has seen and that is no longer in the project
    /// is removed.
    pub fn save(&mut self) -> Result<SaveReport, SessionError> {
        self.record_links(None)?;
        let mut report = save(&self.bus.committed().project, &mut self.files)?;
        let folder = self.folder.clone();
        self.remove_gone_part_folders(&folder, &mut report)?;
        working::write(&folder, self.bus.committed())?;
        // The history is packed with the rest, so everything queued must be on disk first.
        self.flush_history();
        self.write_package()?;
        self.note_saved()?;
        Ok(report)
    }

    /// The files on disk now hold the committed document.
    fn note_saved(&mut self) -> Result<(), SessionError> {
        self.bus.mark_saved()?;
        self.saved = self.bus.digest().to_owned();
        self.on_disk = recovery::disk_digest(self.bus.committed())?;
        self.autosave();
        Ok(())
    }

    /// Save As: copies the project to `target` and continues there. `target` is a folder
    /// (which may exist but must not hold a project) or a `.colletprt` file (which is
    /// replaced if it exists). The original keeps what it had at its last save.
    ///
    /// The copy takes every file of the project folder except the working data (`.collet/`),
    /// and the version history with its named versions and branches, wherever the two keep it.
    /// A target folder that is a git repository already keeps its own, with a warning. The
    /// undo history stays, and the journal moves to the copy; the original's journal is
    /// removed, since what it would recover now lives in the copy.
    pub fn save_as(&mut self, target: &Path) -> Result<SaveReport, SessionError> {
        if self.package.as_deref() == Some(target) {
            return self.save();
        }
        // Links to other files are relative to where the assembly is, so they are rewritten
        // first, and put back if the copy cannot be made.
        let dir = if package::is_package(target) {
            target.parent().unwrap_or(Path::new("."))
        } else {
            target
        };
        let undo = self.record_links(Some(dir))?;
        let saved = self.copy_to(target);
        if saved.is_err() {
            for params in undo {
                let command = if params.get("drawing").is_some() {
                    collet_commands::builtin::drawing::LINK
                } else {
                    COMPONENT_LINK
                };
                self.run(Actor::User, command, params)?;
            }
        }
        saved
    }

    fn copy_to(&mut self, target: &Path) -> Result<SaveReport, SessionError> {
        if package::is_package(target) {
            return self.save_as_package(target);
        }
        let mut files = DiskFiles::new(target);
        if files
            .read(PROJECT_FILE)
            .map_err(io("checking the folder"))?
            .is_some()
        {
            return Err(SessionError::Exists(target.to_owned()));
        }
        // A session that is the only writer of its folder stays so in the copy: it takes the
        // copy's lock before writing there and lets the old folder's go once the move is done.
        let lock = match self.lock {
            Some(_) => Some(ProjectLock::acquire(target)?),
            None => None,
        };
        self.history = None;
        let copied = self
            .copy_project(target)
            .and_then(|()| self.copy_versions(target, false));
        self.attach_history();
        copied?;
        let mut report = save(&self.bus.committed().project, &mut files)?;
        self.remove_gone_part_folders(target, &mut report)?;
        working::write(target, self.bus.committed())?;
        self.relocate(target, files, None, lock)?;
        self.attach_history();
        Ok(report)
    }

    fn save_as_package(&mut self, file: &Path) -> Result<SaveReport, SessionError> {
        let work = package::work_folder(file);
        // Refused while another program has this very file open.
        let lock = ProjectLock::acquire(&work)?;
        package::clear(&work)?;
        // The copy takes the history folder too, so everything queued must be written first.
        self.history = None;
        let copied = self
            .copy_project(&work)
            .and_then(|()| self.copy_versions(&work, true));
        self.attach_history();
        copied?;
        let mut files = DiskFiles::new(&work);
        let mut report = save(&self.bus.committed().project, &mut files)?;
        self.remove_gone_part_folders(&work, &mut report)?;
        working::write(&work, self.bus.committed())?;
        let bytes = package::pack(&work)?;
        package::write_atomic(file, &bytes)?;
        package::mark(&work, &bytes)?;
        self.history = None;
        self.relocate(&work, files, Some(file.to_owned()), Some(lock))?;
        self.attach_history();
        Ok(report)
    }

    /// Copies this project's files to `to`; refuses a target inside the project.
    fn copy_project(&self, to: &Path) -> Result<(), SessionError> {
        if inside(to, &self.folder) {
            return Err(SessionError::Io {
                what: format!("copying the project into `{}`", to.display()),
                source: std::io::Error::new(
                    std::io::ErrorKind::InvalidInput,
                    "the copy cannot go inside the project's own folder",
                ),
            });
        }
        // A package's history is copied by `copy_versions`, into the layout the copy has.
        let skip = self.package.as_ref().map(|_| package::HISTORY);
        copy_folder(&self.folder, to, true, skip)
    }

    /// Takes the version history to the copy at `to`, a package's working copy or a folder.
    fn copy_versions(&mut self, to: &Path, packaged: bool) -> Result<(), SessionError> {
        use collet_vcs::Kept;

        let history = self.folder.join(package::HISTORY);
        let from = match self.package {
            Some(_) => Kept::Folder(&history),
            None => Kept::Project(&self.folder),
        };
        let there = to.join(package::HISTORY);
        let to_kept = if packaged {
            Kept::Folder(&there)
        } else if to.join(".git").exists() {
            self.warnings.push(format!(
                "{} is a git repository already, so it keeps its own version history; \
                 this project's versions stayed with the original.",
                to.display()
            ));
            return Ok(());
        } else {
            Kept::Project(to)
        };
        collet_vcs::copy_history(from, to_kept).map_err(|e| SessionError::Io {
            what: "copying the version history".to_owned(),
            source: std::io::Error::other(e.to_string()),
        })?;
        Ok(())
    }

    /// Continues in `folder` (saved to `package` if that is a `.colletprt`) with a new
    /// journal; the old journal and, for a package, its old working copy are removed.
    fn relocate(
        &mut self,
        folder: &Path,
        files: DiskFiles,
        package: Option<PathBuf>,
        lock: Option<ProjectLock>,
    ) -> Result<(), SessionError> {
        let journal = folder
            .join(WORK_DIR)
            .join("journal")
            .join(format!("{}.jsonl", RandomIds.suffix()));
        let sink = FileSink::create(&journal).map_err(io("creating the journal"))?;
        // The document is about to count as saved, in the new place.
        recovery::remove_if_there(&self.recovery_path())
            .map_err(io("removing the recovery copy"))?;
        self.autosaved = None;
        self.bus.set_journal(Box::new(sink));
        let old = std::mem::replace(&mut self.journal, journal);
        let old_work = self.package.is_some().then(|| self.folder.clone());
        self.files = files;
        self.folder = folder.to_owned();
        self.package = package;
        let project = self.package.as_deref().unwrap_or(folder);
        self.scripts.relocate(folder, project);
        if lock.is_some() {
            self.lock = lock;
        }
        self.note_saved()?;
        self.reload_scripts();
        std::fs::remove_file(&old).map_err(io("removing the old journal"))?;
        if let Some(old_work) = old_work {
            // The old file has what it had at its last save; its working copy is of no use.
            let _ = std::fs::remove_dir_all(old_work);
        }
        Ok(())
    }

    /// Removes part folders that this session has seen and that the committed project no
    /// longer contains. Remembers the parts that are still there, so a part created and
    /// saved this session can be removed by a later save.
    fn remove_gone_part_folders(
        &mut self,
        folder: &Path,
        report: &mut SaveReport,
    ) -> Result<(), SessionError> {
        let current = part_paths(&self.bus.committed().project);
        let gone: Vec<String> = self.part_folders.difference(&current).cloned().collect();
        for path in &gone {
            delete_part_folder(folder, path)?;
            self.part_folders.remove(path);
            report.removed.push(path.clone());
        }
        self.part_folders.extend(current);
        report.removed.sort();
        Ok(())
    }
}

/// The folder of every part, assembly and drawing in `project`.
pub(super) fn part_paths(project: &Project) -> BTreeSet<String> {
    project
        .parts()
        .map(|part| part.path.clone())
        .chain(project.assemblies().map(|a| a.path.clone()))
        .chain(project.drawings().map(|d| d.path.clone()))
        .collect()
}

/// Deletes `relative` under `project`. A missing folder is fine. A path that is the project
/// itself, or that does not stay inside it, is refused.
pub(super) fn delete_part_folder(project: &Path, relative: &str) -> Result<(), SessionError> {
    let refused = |message: String| SessionError::Io {
        what: format!("removing part folder `{relative}`"),
        source: std::io::Error::new(std::io::ErrorKind::InvalidInput, message),
    };
    collet_doc::check_path(relative).map_err(refused)?;
    let target = project.join(relative);
    if !target.exists() {
        return Ok(());
    }
    if !inside(&target, project) || inside(project, &target) {
        return Err(refused(format!(
            "`{}` is outside the project",
            target.display()
        )));
    }
    std::fs::remove_dir_all(&target).map_err(io(format!("removing `{}`", target.display())))
}

/// True if `folder` is `project` or lies inside it, as far as the file system can tell (the
/// folder need not exist yet).
pub(super) fn inside(folder: &Path, project: &Path) -> bool {
    real_path(folder).starts_with(real_path(project))
}

/// `path` as far as the file system knows it: the nearest part of it that exists, made
/// absolute, with the rest after it.
pub(super) fn real_path(path: &Path) -> PathBuf {
    let mut rest = Vec::new();
    let mut at = path.to_owned();
    loop {
        if at.as_os_str().is_empty() {
            at = PathBuf::from(".");
        }
        if let Ok(found) = at.canonicalize() {
            return rest
                .iter()
                .rev()
                .fold(found, |path: PathBuf, part| path.join(part));
        }
        match (at.file_name().map(ToOwned::to_owned), at.parent()) {
            (Some(name), Some(parent)) => {
                rest.push(name);
                at = parent.to_owned();
            }
            _ => return path.to_owned(),
        }
    }
}

/// Copies the files under `from` into `to`, making folders as needed. At the top level the
/// working data, `.git` and `skip` are left out.
pub(super) fn copy_folder(
    from: &Path,
    to: &Path,
    top: bool,
    skip: Option<&str>,
) -> Result<(), SessionError> {
    std::fs::create_dir_all(to).map_err(io(format!("making `{}`", to.display())))?;
    let entries = std::fs::read_dir(from).map_err(io(format!("reading `{}`", from.display())))?;
    for entry in entries {
        let entry = entry.map_err(io(format!("reading `{}`", from.display())))?;
        let name = entry.file_name();
        if top && (name == WORK_DIR || name == ".git" || skip.is_some_and(|s| name == s)) {
            continue;
        }
        let kind = entry
            .file_type()
            .map_err(io(format!("reading `{}`", entry.path().display())))?;
        let target = to.join(&name);
        if kind.is_dir() {
            copy_folder(&entry.path(), &target, false, None)?;
        } else if kind.is_file() {
            std::fs::copy(entry.path(), &target)
                .map_err(io(format!("copying `{}`", entry.path().display())))?;
        }
        // Links are left out: a copy must not reach back into the original.
    }
    Ok(())
}
