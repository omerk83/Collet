//! Where project files live: a folder on disk, or memory for tests and previews.
//!
//! Paths are relative to the project folder and use `/` on every platform.

use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};

/// A flat view of a project folder.
pub trait Files {
    /// The file's text, or `None` if it does not exist.
    fn read(&self, path: &str) -> io::Result<Option<String>>;
    /// Creates or replaces a file, creating folders as needed.
    fn write(&mut self, path: &str, content: &str) -> io::Result<()>;
    /// Removes a file. Removing a missing file is not an error.
    fn remove(&mut self, path: &str) -> io::Result<()>;
    /// Names of the files directly inside `dir`, sorted. A missing folder is empty.
    fn list(&self, dir: &str) -> io::Result<Vec<String>>;
}

/// Files in memory.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MemFiles {
    /// Path to content.
    pub files: BTreeMap<String, String>,
}

impl Files for MemFiles {
    fn read(&self, path: &str) -> io::Result<Option<String>> {
        Ok(self.files.get(path).cloned())
    }

    fn write(&mut self, path: &str, content: &str) -> io::Result<()> {
        self.files.insert(path.to_owned(), content.to_owned());
        Ok(())
    }

    fn remove(&mut self, path: &str) -> io::Result<()> {
        self.files.remove(path);
        Ok(())
    }

    fn list(&self, dir: &str) -> io::Result<Vec<String>> {
        let prefix = format!("{dir}/");
        Ok(self
            .files
            .keys()
            .filter_map(|p| p.strip_prefix(&prefix))
            .filter(|rest| !rest.contains('/'))
            .map(str::to_owned)
            .collect())
    }
}

/// Files in a folder on disk. Writes are atomic: the content goes to a temporary file in the
/// same folder, which is then renamed over the target, so a crash never leaves half a file.
#[derive(Debug, Clone)]
pub struct DiskFiles {
    root: PathBuf,
}

impl DiskFiles {
    /// A view of the folder `root`.
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    fn full(&self, path: &str) -> PathBuf {
        path.split('/')
            .fold(self.root.clone(), |p, part| p.join(part))
    }
}

fn missing_is_ok<T: Default>(result: io::Result<T>) -> io::Result<Option<T>> {
    match result {
        Ok(v) => Ok(Some(v)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

impl Files for DiskFiles {
    fn read(&self, path: &str) -> io::Result<Option<String>> {
        missing_is_ok(std::fs::read_to_string(self.full(path)))
    }

    fn write(&mut self, path: &str, content: &str) -> io::Result<()> {
        let target = self.full(path);
        let folder = target.parent().unwrap_or(Path::new("."));
        std::fs::create_dir_all(folder)?;
        let name = target
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("file");
        let temporary = folder.join(format!(".{name}.tmp"));
        std::fs::write(&temporary, content)?;
        std::fs::rename(&temporary, &target)
    }

    fn remove(&mut self, path: &str) -> io::Result<()> {
        missing_is_ok(std::fs::remove_file(self.full(path))).map(|_| ())
    }

    fn list(&self, dir: &str) -> io::Result<Vec<String>> {
        let Some(entries) = missing_is_ok(std::fs::read_dir(self.full(dir)).map(Some))?.flatten()
        else {
            return Ok(Vec::new());
        };
        let mut names = Vec::new();
        for entry in entries {
            let entry = entry?;
            if entry.file_type()?.is_file()
                && let Some(name) = entry.file_name().to_str()
            {
                names.push(name.to_owned());
            }
        }
        names.sort();
        Ok(names)
    }
}
