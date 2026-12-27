//! Copying a history to a new place, for Save As.

use std::path::Path;

use git2::{Repository, RepositoryInitOptions};

use crate::{Result, VersionError};

/// What makes up a history: the entries, the branches and named versions, and the current
/// branch. Settings, hooks and remote addresses of a repository are not part of it.
const PARTS: [&str; 4] = ["HEAD", "packed-refs", "refs", "objects"];

/// Where a history is kept.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kept<'a> {
    /// In the `history` folder of a package.
    Folder(&'a Path),
    /// In the git repository of this project folder.
    Project(&'a Path),
}

impl Kept<'_> {
    fn git_dir(self) -> std::path::PathBuf {
        match self {
            Kept::Folder(folder) => folder.to_owned(),
            Kept::Project(folder) => folder.join(".git"),
        }
    }
}

/// Copies the history at `from` to `to`, which must not hold one. `false` if `from` has none.
pub fn copy_history(from: Kept<'_>, to: Kept<'_>) -> Result<bool> {
    let source = from.git_dir();
    if !source.join("HEAD").is_file() {
        return Ok(false);
    }
    let target = to.git_dir();
    if target.join("HEAD").exists() {
        return Err(VersionError::Store(
            "there is a history there already".to_owned(),
        ));
    }
    let mut options = RepositoryInitOptions::new();
    options.mkpath(true).external_template(false);
    match to {
        Kept::Folder(folder) => {
            options.bare(true);
            Repository::init_opts(folder, &options)?;
        }
        Kept::Project(folder) => {
            Repository::init_opts(folder, &options)?;
        }
    }
    for part in PARTS {
        copy(&source.join(part), &target.join(part))
            .map_err(|e| VersionError::Store(e.to_string()))?;
    }
    if let Kept::Project(_) = to {
        // The index stays in step with the current entry, as the store keeps it.
        let repo = Repository::open(&target)?;
        if let Ok(head) = repo.head() {
            let mut index = repo.index()?;
            index.read_tree(&head.peel_to_tree()?)?;
            index.write()?;
        }
    }
    Ok(true)
}

fn copy(from: &Path, to: &Path) -> std::io::Result<()> {
    if from.is_dir() {
        std::fs::create_dir_all(to)?;
        for entry in std::fs::read_dir(from)? {
            let entry = entry?;
            copy(&entry.path(), &to.join(entry.file_name()))?;
        }
    } else if from.is_file() {
        std::fs::copy(from, to)?;
    }
    Ok(())
}
