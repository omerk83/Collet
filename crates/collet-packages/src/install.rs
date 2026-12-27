//! Installing, removing and checking packages under one folder (a project's `scripts/`, or the
//! user's `plugins/`).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::{
    Entry, Error, Kind, Location, MANIFEST, Manifest, digest, io, sha256, valid_name, valid_path,
    valid_version,
};

/// The record beside the installed packages.
pub const LOCK: &str = "packages.lock.json";

const FILE_LIMIT: u64 = 100 << 20;
const PACKAGE_LIMIT: u64 = 300 << 20;

/// One installed package, as it was installed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Installed {
    /// The version.
    pub version: String,
    /// Scripts or a plugin.
    pub kind: Kind,
    /// Where it came from, as it was typed. Shown to people, never used to decide anything.
    pub source: String,
    /// Every file with its SHA-256.
    pub files: BTreeMap<String, String>,
}

impl Installed {
    /// One hash for the whole package.
    pub fn digest(&self) -> String {
        digest(&self.files)
    }
}

/// `packages.lock.json`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Lock {
    /// The format of this file: 1.
    pub format: u32,
    /// By package name.
    pub packages: BTreeMap<String, Installed>,
}

/// Why an installed package may not be used.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem(pub String);

/// The record in `root`. No record means nothing is installed; a damaged one is an error, so
/// that it is not silently written over.
pub fn installed(root: &Path) -> Result<Lock, Error> {
    let path = root.join(LOCK);
    let text = match std::fs::read(&path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return Ok(Lock {
                format: 1,
                ..Lock::default()
            });
        }
        Err(e) => return Err(Error::Io(path, e)),
    };
    let lock: Lock = serde_json::from_slice(&text)
        .map_err(|e| Error::Invalid(format!("{}: {e}", path.display())))?;
    // The record travels with a project, so what it names is checked like anything else.
    for (name, package) in &lock.packages {
        if !valid_name(name)
            || !valid_version(&package.version)
            || !package.files.keys().all(|p| valid_path(p))
        {
            return Err(Error::Invalid(format!(
                "{}: `{name}` is not a usable record",
                path.display()
            )));
        }
    }
    Ok(lock)
}

fn save(root: &Path, lock: &Lock) -> Result<(), Error> {
    let path = root.join(LOCK);
    let temp = root.join(format!(".{LOCK}.tmp"));
    let mut text = serde_json::to_string_pretty(lock).map_err(|e| Error::Invalid(e.to_string()))?;
    text.push('\n');
    std::fs::write(&temp, text).map_err(io(&temp))?;
    std::fs::rename(&temp, &path).map_err(io(&path))
}

/// Every file under `folder`, `/`-separated, with its hash. A link is listed with no hash, so
/// that it never matches.
fn hashes(folder: &Path) -> Result<BTreeMap<String, String>, Error> {
    let mut found = BTreeMap::new();
    let mut pending: Vec<(PathBuf, String)> = vec![(folder.to_owned(), String::new())];
    while let Some((dir, prefix)) = pending.pop() {
        for entry in std::fs::read_dir(&dir).map_err(io(&dir))? {
            let entry = entry.map_err(io(&dir))?;
            let name = format!("{prefix}{}", entry.file_name().to_string_lossy());
            let kind = entry.file_type().map_err(io(&entry.path()))?;
            if kind.is_dir() {
                pending.push((entry.path(), format!("{name}/")));
            } else if kind.is_file() {
                let path = entry.path();
                found.insert(name, sha256(&std::fs::read(&path).map_err(io(&path))?));
            } else {
                found.insert(name, String::new());
            }
        }
    }
    Ok(found)
}

/// Whether the installed package `name` is still what was installed: the same files, no more,
/// no fewer. A plugin's folder may also hold what it writes for itself, so only the files that
/// were installed are compared for plugins.
pub fn verify(root: &Path, name: &str, record: &Installed) -> Result<(), Problem> {
    let folder = root.join(name);
    let changed = |what: String| {
        Problem(format!(
            "package {name} was changed after it was installed ({what}); install it again"
        ))
    };
    let now = hashes(&folder).map_err(|e| changed(e.to_string()))?;
    for (path, hash) in &record.files {
        match now.get(path) {
            Some(found) if found.eq_ignore_ascii_case(hash) => {}
            Some(_) => return Err(changed(format!("{path} differs"))),
            None => return Err(changed(format!("{path} is missing"))),
        }
    }
    if record.kind == Kind::Scripts
        && let Some(extra) = now.keys().find(|p| !record.files.contains_key(*p))
    {
        return Err(changed(format!("{extra} was added")));
    }
    Ok(())
}

/// Installs, or updates to, a version of `name` from `registry` into `root/<name>/`. Every file
/// is checked against the index before anything is put in place. The same version with other
/// content than the one installed is refused: a version does not change.
pub fn install(
    root: &Path,
    registry: &Location,
    name: &str,
    version: Option<&str>,
    kind: Kind,
) -> Result<Installed, Error> {
    let index = registry.read_index()?;
    let entry = index.find(name, version).ok_or_else(|| {
        Error::Invalid(match version {
            Some(v) => format!("the registry has no {name} {v}"),
            None => format!("the registry has no {name}"),
        })
    })?;
    if entry.kind != kind {
        return Err(Error::Invalid(format!(
            "{name} is a {} package",
            match entry.kind {
                Kind::Scripts => "script",
                Kind::Plugin => "plugin",
            }
        )));
    }
    let mut lock = installed(root)?;
    let target = root.join(name);
    match lock.packages.get(name) {
        Some(old) if old.version == entry.version && old.digest() != digest(&entry.files) => {
            return Err(Error::Changed(format!(
                "{name} {} in the registry is not the {name} {} that was installed; a version \
                 does not change, so it is refused",
                entry.version, entry.version
            )));
        }
        Some(_) => {}
        None if target.exists() => {
            return Err(Error::Invalid(format!(
                "{} is already there and was not installed by Collet",
                target.display()
            )));
        }
        None => {}
    }
    let temp = root.join(format!(".{name}.tmp"));
    let _ = std::fs::remove_dir_all(&temp);
    std::fs::create_dir_all(&temp).map_err(io(&temp))?;
    let fetched = fetch(registry, entry, &temp);
    let manifest = match fetched {
        Ok(manifest) => manifest,
        Err(e) => {
            let _ = std::fs::remove_dir_all(&temp);
            return Err(e);
        }
    };
    if manifest.name != entry.name || manifest.version != entry.version || manifest.kind != kind {
        let _ = std::fs::remove_dir_all(&temp);
        return Err(Error::Invalid(format!(
            "{name} {}: {MANIFEST} does not agree with the index",
            entry.version
        )));
    }
    if kind == Kind::Plugin {
        make_runnable(&temp).map_err(io(&temp))?;
    }
    let old = root.join(format!(".{name}.old"));
    let _ = std::fs::remove_dir_all(&old);
    if target.exists() {
        std::fs::rename(&target, &old).map_err(io(&target))?;
    }
    if let Err(e) = std::fs::rename(&temp, &target) {
        let _ = std::fs::rename(&old, &target);
        return Err(Error::Io(target, e));
    }
    let record = Installed {
        version: entry.version.clone(),
        kind,
        source: registry.text(),
        files: entry.files.clone(),
    };
    lock.packages.insert(name.to_owned(), record.clone());
    save(root, &lock)?;
    let _ = std::fs::remove_dir_all(&old);
    Ok(record)
}

/// A plugin's program, as `plugin.json` names it, has to be executable.
#[cfg(unix)]
fn make_runnable(folder: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let Ok(text) = std::fs::read(folder.join("plugin.json")) else {
        return Ok(());
    };
    let manifest: serde_json::Value = serde_json::from_slice(&text).unwrap_or_default();
    match manifest["executable"].as_str() {
        Some(name) if valid_path(name) && folder.join(name).is_file() => {
            std::fs::set_permissions(folder.join(name), std::fs::Permissions::from_mode(0o755))
        }
        _ => Ok(()),
    }
}

#[cfg(not(unix))]
fn make_runnable(_: &Path) -> std::io::Result<()> {
    Ok(())
}

/// Writes the files of `entry` into `folder`, each checked, and reads the manifest.
fn fetch(registry: &Location, entry: &Entry, folder: &Path) -> Result<Manifest, Error> {
    let mut total = 0u64;
    let mut manifest = None;
    for (path, hash) in &entry.files {
        let from = format!("packages/{}/{}/{path}", entry.name, entry.version);
        let bytes = registry.read(&from, FILE_LIMIT)?;
        total += bytes.len() as u64;
        if total > PACKAGE_LIMIT {
            return Err(Error::Invalid(format!(
                "{}: the package is too large",
                entry.name
            )));
        }
        if !sha256(&bytes).eq_ignore_ascii_case(hash) {
            return Err(Error::Changed(format!(
                "{} {}: {path} is not the file the registry's index lists; it is refused",
                entry.name, entry.version
            )));
        }
        if path == MANIFEST {
            manifest = Some(Manifest::parse(&bytes)?);
        }
        let to = folder.join(path);
        if let Some(parent) = to.parent() {
            std::fs::create_dir_all(parent).map_err(io(parent))?;
        }
        std::fs::write(&to, bytes).map_err(io(&to))?;
    }
    manifest.ok_or_else(|| Error::Invalid(format!("{}: no {MANIFEST}", entry.name)))
}

/// Removes an installed package and its record. A folder that Collet did not install is left.
pub fn remove(root: &Path, name: &str) -> Result<(), Error> {
    let mut lock = installed(root)?;
    if lock.packages.remove(name).is_none() {
        return Err(Error::Invalid(format!("{name} is not installed")));
    }
    let target = root.join(name);
    if target.exists() {
        std::fs::remove_dir_all(&target).map_err(io(&target))?;
    }
    save(root, &lock)
}
