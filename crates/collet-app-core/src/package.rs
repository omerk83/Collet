//! The `.colletprt` container: a project in one file (ADR-0017).
//!
//! A package is a zip of the project tree as it is on disk (`project.json`, `parts/...`, the
//! JSON files of ADR-0004, unchanged) plus a `history/` folder reserved for the versions of a
//! later block. Entries are stored, not compressed, in byte order of their names, with a fixed
//! time stamp, so the same project always gives the same bytes and unpacking then packing is
//! the identity.
//!
//! A session never works inside the zip. It works on an unpacked copy in the user's cache
//! ([`work_folder`], one folder per package path) and packs it again on save.

use std::io::{Cursor, Read, Write};
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, DateTime, ZipArchive, ZipWriter};

/// The file extension of a part file.
pub const EXTENSION: &str = "colletprt";

/// The file extension of an assembly file (ADR-0048): the same container.
pub const ASSEMBLY_EXTENSION: &str = "colletasm";

/// The extension of a drawing file.
pub const DRAWING_EXTENSION: &str = "colletdrw";

/// The folder inside the package reserved for version history.
pub const HISTORY: &str = "history";

/// Top-level names of a working folder that are not part of the project.
const NOT_PACKED: [&str; 3] = [".collet", ".git", ".gitignore"];

/// Why a package could not be read or written.
#[derive(Debug, thiserror::Error)]
pub enum PackageError {
    /// A file or folder could not be read or written.
    #[error("{what}: {source}")]
    Io {
        /// What was being done.
        what: String,
        /// The cause.
        source: std::io::Error,
    },
    /// The file is not a package.
    #[error("`{path}` is not a valid Collet file: {message}")]
    Invalid {
        /// The file.
        path: String,
        /// What is wrong.
        message: String,
    },
}

fn io(what: impl Into<String>) -> impl FnOnce(std::io::Error) -> PackageError {
    let what = what.into();
    move |source| PackageError::Io { what, source }
}

fn has_extension(path: &Path, extension: &str) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case(extension))
}

/// True if `path` names a package (a part, assembly or drawing file) by its extension (any
/// case).
pub fn is_package(path: &Path) -> bool {
    has_extension(path, EXTENSION) || is_assembly(path) || is_drawing(path)
}

/// True if `path` names an assembly file.
pub fn is_assembly(path: &Path) -> bool {
    has_extension(path, ASSEMBLY_EXTENSION)
}

/// True if `path` names a drawing file.
pub fn is_drawing(path: &Path) -> bool {
    has_extension(path, DRAWING_EXTENSION)
}

/// The user's cache folder for Collet: `%LOCALAPPDATA%\Collet` on Windows,
/// `~/Library/Caches/Collet` on macOS, `$XDG_CACHE_HOME/collet` or `~/.cache/collet` elsewhere;
/// the system's temporary folder if none of these is known.
pub fn cache_folder() -> PathBuf {
    let var = |name: &str| {
        std::env::var_os(name)
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
    };
    let found = if cfg!(windows) {
        var("LOCALAPPDATA").map(|p| p.join("Collet"))
    } else if cfg!(target_os = "macos") {
        var("HOME").map(|p| p.join("Library/Caches/Collet"))
    } else {
        var("XDG_CACHE_HOME")
            .map(|p| p.join("collet"))
            .or_else(|| var("HOME").map(|p| p.join(".cache/collet")))
    };
    found.unwrap_or_else(|| std::env::temp_dir().join("collet-cache"))
}

/// The folder a session works in for the package at `file`: one per file path, under the
/// cache folder, named after the file and a hash of its full path. The cache folder can be
/// moved with `COLLET_CACHE` (tests, portable installs).
pub fn work_folder(file: &Path) -> PathBuf {
    let root = std::env::var_os("COLLET_CACHE")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(cache_folder);
    let full = file.canonicalize().unwrap_or_else(|_| {
        // The file need not exist yet (Save As): its folder does.
        match (
            file.parent().and_then(|p| p.canonicalize().ok()),
            file.file_name(),
        ) {
            (Some(parent), Some(name)) => parent.join(name),
            _ => file.to_owned(),
        }
    });
    let mut hash = Sha256::new();
    hash.update(full.to_string_lossy().as_bytes());
    let digest: String = hash
        .finalize()
        .iter()
        .take(6)
        .map(|b| format!("{b:02x}"))
        .collect();
    let stem = file
        .file_stem()
        .map_or_else(|| "part".to_owned(), |s| s.to_string_lossy().into_owned());
    let stem: String = stem
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .take(40)
        .collect();
    root.join("projects").join(format!("{stem}-{digest}"))
}

/// A name inside a package that is safe to unpack: relative, `/`-separated, no `.` or `..`,
/// no drive letters, nothing the file system treats specially.
fn safe(name: &str) -> bool {
    let name = name.strip_suffix('/').unwrap_or(name);
    !name.is_empty()
        && !name.contains(['\\', ':', '\0'])
        && name
            .split('/')
            .all(|part| !part.is_empty() && part != "." && part != "..")
}

/// Every file under `folder` as `(name inside the package, path)`, sorted by name.
fn collect(folder: &Path) -> Result<Vec<(String, PathBuf)>, PackageError> {
    fn walk(
        dir: &Path,
        prefix: &str,
        out: &mut Vec<(String, PathBuf)>,
    ) -> Result<(), PackageError> {
        let read = |p: &Path| format!("reading `{}`", p.display());
        for entry in std::fs::read_dir(dir).map_err(io(read(dir)))? {
            let entry = entry.map_err(io(read(dir)))?;
            let name = entry.file_name().to_string_lossy().into_owned();
            let top = prefix.is_empty();
            // The atomic writes of the document leave `.name.tmp` files behind only on a crash.
            if (top && NOT_PACKED.contains(&name.as_str()))
                || (name.starts_with('.') && name.ends_with(".tmp"))
            {
                continue;
            }
            let full = format!("{prefix}{name}");
            let kind = entry.file_type().map_err(io(read(&entry.path())))?;
            if kind.is_dir() {
                walk(&entry.path(), &format!("{full}/"), out)?;
            } else if kind.is_file() {
                out.push((full, entry.path()));
            }
        }
        Ok(())
    }
    let mut files = Vec::new();
    walk(folder, "", &mut files)?;
    files.sort_by(|a, b| a.0.as_bytes().cmp(b.0.as_bytes()));
    Ok(files)
}

/// The first link in the project tree in `folder` that leads out of it, or nowhere. Collet
/// writes through the names it finds there, so such a link in a project from someone else
/// would let it write anywhere. `None` for a folder without one.
pub fn link_out(folder: &Path) -> Option<PathBuf> {
    let home = folder.canonicalize().ok()?;
    let mut pending = vec![folder.to_owned()];
    while let Some(dir) = pending.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            let path = entry.path();
            if kind.is_symlink() {
                if !path.canonicalize().is_ok_and(|to| to.starts_with(&home)) {
                    return Some(path);
                }
            } else if kind.is_dir() {
                pending.push(path);
            }
        }
    }
    None
}

/// The package of the project tree in `folder`, as bytes.
pub fn pack(folder: &Path) -> Result<Vec<u8>, PackageError> {
    let options = SimpleFileOptions::default()
        .compression_method(CompressionMethod::Stored)
        .last_modified_time(DateTime::default())
        .unix_permissions(0o644);
    let failed = |e: zip::result::ZipError| PackageError::Io {
        what: "building the package".to_owned(),
        source: std::io::Error::other(e),
    };
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    // The history folder is always there, empty until a later block fills it. A name is
    // written as a folder entry only when nothing inside it is.
    let files = collect(folder)?;
    let has_history = files.iter().any(|(n, _)| n.starts_with("history/"));
    let mut entries: Vec<(String, Option<PathBuf>)> =
        files.into_iter().map(|(n, p)| (n, Some(p))).collect();
    if !has_history {
        entries.push((format!("{HISTORY}/"), None));
        entries.sort_by(|a, b| a.0.as_bytes().cmp(b.0.as_bytes()));
    }
    for (name, path) in entries {
        match path {
            None => zip
                .add_directory(name, options.unix_permissions(0o755))
                .map_err(failed)?,
            Some(path) => {
                let bytes =
                    std::fs::read(&path).map_err(io(format!("reading `{}`", path.display())))?;
                zip.start_file(name, options).map_err(failed)?;
                zip.write_all(&bytes).map_err(io("building the package"))?;
            }
        }
    }
    Ok(zip.finish().map_err(failed)?.into_inner())
}

/// Writes `bytes` to `file` atomically (a temporary file next to it, then a rename). Does
/// nothing if the file already holds exactly these bytes, so its time stamp stays.
pub fn write_atomic(file: &Path, bytes: &[u8]) -> Result<(), PackageError> {
    if std::fs::read(file).is_ok_and(|current| current == bytes) {
        return Ok(());
    }
    let name = file
        .file_name()
        .map_or_else(|| "part".to_owned(), |n| n.to_string_lossy().into_owned());
    let temporary = file.with_file_name(format!(".{name}.tmp"));
    // On disk before it takes the file's place, so that a power cut cannot leave the person
    // with an empty file where their part was.
    std::fs::File::create(&temporary)
        .and_then(|mut out| out.write_all(bytes).and_then(|()| out.sync_all()))
        .map_err(io(format!("writing `{}`", temporary.display())))?;
    std::fs::rename(&temporary, file).map_err(|source| {
        let _ = std::fs::remove_file(&temporary);
        PackageError::Io {
            what: format!("replacing `{}`", file.display()),
            source,
        }
    })
}

/// The most one file of a package may hold, unpacked.
const ENTRY_LIMIT: u64 = 512 << 20;
/// The most a package may hold, unpacked.
const TOTAL_LIMIT: u64 = 2 << 30;
/// A package that unpacks to more than this must also not be more than [`RATIO_LIMIT`] times
/// its own size: geometry and history do not shrink that much, a zip bomb does.
const RATIO_FREE: u64 = 256 << 20;
const RATIO_LIMIT: u64 = 100;
/// The most files and folders in a package.
const COUNT_LIMIT: usize = 200_000;

/// Refuses a package, before anything is unpacked, that would fill the memory or the disk.
/// The sizes are the ones the package states; reading stops at them ([`bounded`]).
fn check_size(
    archive: &mut ZipArchive<Cursor<&[u8]>>,
    packed: u64,
    total_limit: u64,
) -> Result<(), String> {
    if archive.len() > COUNT_LIMIT {
        return Err(format!("it holds more than {COUNT_LIMIT} files"));
    }
    let mut total = 0_u64;
    for index in 0..archive.len() {
        let size = archive
            .by_index_raw(index)
            .map_err(|e| e.to_string())?
            .size();
        total = total.saturating_add(size);
        if size > ENTRY_LIMIT || total > total_limit {
            return Err("it unpacks to more than Collet opens".to_owned());
        }
    }
    if total > RATIO_FREE && total / RATIO_LIMIT > packed {
        return Err("it unpacks to far more than its size, as a zip bomb does".to_owned());
    }
    Ok(())
}

/// Copies an entry, and no more than it says it holds.
fn bounded(entry: impl Read, size: u64, out: &mut impl Write) -> std::io::Result<()> {
    let copied = std::io::copy(&mut entry.take(size + 1), out)?;
    if copied > size {
        return Err(std::io::Error::other("an entry is longer than it says"));
    }
    Ok(())
}

/// Unpacks `bytes` (the package read from `file`, which names it in messages) into `folder`,
/// which is made if needed. Existing files with the same names are replaced.
pub fn unpack(bytes: &[u8], file: &Path, folder: &Path) -> Result<(), PackageError> {
    let invalid = |message: String| PackageError::Invalid {
        path: file.display().to_string(),
        message,
    };
    let mut archive = ZipArchive::new(Cursor::new(bytes)).map_err(|e| invalid(e.to_string()))?;
    check_size(&mut archive, bytes.len() as u64, TOTAL_LIMIT).map_err(invalid)?;
    // Check every name before writing anything.
    for index in 0..archive.len() {
        let entry = archive
            .by_index(index)
            .map_err(|e| invalid(e.to_string()))?;
        let name = entry.name().map_err(|e| invalid(e.to_string()))?;
        if !safe(&name) {
            return Err(invalid(format!("the entry `{name}` is not allowed")));
        }
    }
    if archive.by_name("project.json").is_err() {
        return Err(invalid("it has no project.json".to_owned()));
    }
    for index in 0..archive.len() {
        let mut entry = archive
            .by_index(index)
            .map_err(|e| invalid(e.to_string()))?;
        let name = entry
            .name()
            .map_err(|e| invalid(e.to_string()))?
            .into_owned();
        let target = name
            .trim_end_matches('/')
            .split('/')
            .fold(folder.to_owned(), |p, part| p.join(part));
        if entry.is_dir() {
            std::fs::create_dir_all(&target)
                .map_err(io(format!("making `{}`", target.display())))?;
            continue;
        }
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent)
                .map_err(io(format!("making `{}`", parent.display())))?;
        }
        let size = entry.size();
        std::fs::File::create(&target)
            .and_then(|mut out| bounded(&mut entry, size, &mut out))
            .map_err(io(format!("writing `{}`", target.display())))?;
    }
    Ok(())
}

/// The hash that identifies the bytes of a package, as hex.
pub fn digest(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

const MARKER: &str = ".collet/packed";

/// Notes that `folder` and the package with these `bytes` held the same project when this was
/// called. A later difference between the two is then a save that never reached the file.
pub fn mark(folder: &Path, bytes: &[u8]) -> Result<(), PackageError> {
    let marker = folder.join(MARKER);
    if let Some(parent) = marker.parent() {
        std::fs::create_dir_all(parent).map_err(io(format!("making `{}`", parent.display())))?;
    }
    std::fs::write(&marker, digest(bytes)).map_err(io(format!("writing `{}`", marker.display())))
}

/// True if `folder` holds work that the package at `bytes` does not: the folder was last in
/// step with exactly this package (see [`mark`]), but its files pack to something else. That
/// happens when the program stopped after saving the folder and before writing the file.
pub fn has_unsaved_work(folder: &Path, bytes: &[u8]) -> bool {
    let marked = std::fs::read_to_string(folder.join(MARKER)).ok();
    marked.as_deref() == Some(digest(bytes).as_str())
        && pack(folder).is_ok_and(|packed| packed != bytes)
}

/// True if `folder` was last in step with exactly this package and still packs to it.
pub fn in_step(folder: &Path, bytes: &[u8]) -> bool {
    let marked = std::fs::read_to_string(folder.join(MARKER)).ok();
    marked.as_deref() == Some(digest(bytes).as_str())
        && pack(folder).is_ok_and(|packed| packed == bytes)
}

/// The text files of a package by name, for comparing a package with a document. Folders and
/// files that are not text are left out.
pub fn texts(
    bytes: &[u8],
    file: &Path,
) -> Result<std::collections::BTreeMap<String, String>, PackageError> {
    let invalid = |message: String| PackageError::Invalid {
        path: file.display().to_string(),
        message,
    };
    let mut archive = ZipArchive::new(Cursor::new(bytes)).map_err(|e| invalid(e.to_string()))?;
    // The texts are held in memory, so their limit is lower.
    check_size(&mut archive, bytes.len() as u64, ENTRY_LIMIT).map_err(invalid)?;
    let mut found = std::collections::BTreeMap::new();
    for index in 0..archive.len() {
        let mut entry = archive
            .by_index(index)
            .map_err(|e| invalid(e.to_string()))?;
        let name = entry
            .name()
            .map_err(|e| invalid(e.to_string()))?
            .into_owned();
        let size = entry.size();
        let mut data = Vec::new();
        if entry.is_dir() || bounded(&mut entry, size, &mut data).is_err() {
            continue;
        }
        if let Ok(text) = String::from_utf8(data) {
            found.insert(name, text);
        }
    }
    Ok(found)
}

/// Removes everything in `folder` that a package holds (all but `.collet/`, the session's own
/// working data), so that unpacking gives exactly the package's files.
pub fn clear(folder: &Path) -> Result<(), PackageError> {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return Ok(());
    };
    for entry in entries {
        let entry = entry.map_err(io(format!("reading `{}`", folder.display())))?;
        if entry.file_name() == ".collet" {
            continue;
        }
        let path = entry.path();
        let removed = if entry.file_type().is_ok_and(|k| k.is_dir()) {
            std::fs::remove_dir_all(&path)
        } else {
            std::fs::remove_file(&path)
        };
        removed.map_err(io(format!("removing `{}`", path.display())))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("collet-pkg-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).expect("makes");
        folder
    }

    fn tree(folder: &Path) {
        std::fs::create_dir_all(folder.join("parts/a/features")).expect("makes");
        std::fs::write(folder.join("project.json"), "{}\n").expect("writes");
        std::fs::write(folder.join("parts/a/part.json"), "{}\n").expect("writes");
        std::fs::write(folder.join("parts/a/features/f.json"), "{}\n").expect("writes");
        std::fs::create_dir_all(folder.join(".collet")).expect("makes");
        std::fs::write(folder.join(".collet/lock"), "").expect("writes");
        std::fs::write(folder.join(".gitignore"), "/.collet/\n").expect("writes");
    }

    #[test]
    fn packing_is_deterministic_and_unpacking_is_its_inverse() {
        let a = temp("a");
        tree(&a);
        let first = pack(&a).expect("packs");
        // Another folder, files written in another order, later: the same bytes.
        let b = temp("b");
        std::fs::write(b.join("project.json"), "{}\n").expect("writes");
        std::fs::create_dir_all(b.join("parts/a/features")).expect("makes");
        std::fs::write(b.join("parts/a/features/f.json"), "{}\n").expect("writes");
        std::fs::write(b.join("parts/a/part.json"), "{}\n").expect("writes");
        assert_eq!(pack(&b).expect("packs"), first);

        let c = temp("c");
        unpack(&first, Path::new("x.colletprt"), &c).expect("unpacks");
        assert!(c.join("project.json").is_file());
        assert!(c.join(HISTORY).is_dir());
        assert!(!c.join(".collet").exists());
        assert_eq!(pack(&c).expect("packs"), first);

        let names: Vec<String> = ZipArchive::new(Cursor::new(first.as_slice()))
            .expect("zip")
            .file_names()
            .filter_map(|name| name.ok().map(std::borrow::Cow::into_owned))
            .collect();
        assert_eq!(
            names,
            [
                "history/",
                "parts/a/features/f.json",
                "parts/a/part.json",
                "project.json"
            ]
        );
        for folder in [a, b, c] {
            std::fs::remove_dir_all(folder).expect("cleanup");
        }
    }

    #[test]
    fn unsafe_names_are_refused_and_nothing_is_written() {
        for bad in ["../evil.json", "/abs.json", "a/../../b", "c:/x", "a\\b"] {
            let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
            let options =
                SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
            zip.start_file("project.json", options).expect("starts");
            zip.start_file(bad, options).expect("starts");
            let bytes = zip.finish().expect("finishes").into_inner();
            let target = temp("bad");
            let result = unpack(&bytes, Path::new("x.colletprt"), &target);
            assert!(matches!(result, Err(PackageError::Invalid { .. })), "{bad}");
            assert!(!target.join("project.json").exists(), "{bad}");
            std::fs::remove_dir_all(target).expect("cleanup");
        }
        let target = temp("junk");
        assert!(unpack(b"not a zip", Path::new("x.colletprt"), &target).is_err());
        std::fs::remove_dir_all(target).expect("cleanup");
    }

    #[test]
    fn extension_and_work_folder() {
        assert!(is_package(Path::new("a/B.ColletPrt")));
        assert!(!is_package(Path::new("a/project.json")));
        let one = work_folder(Path::new("/tmp/a/x.colletprt"));
        let two = work_folder(Path::new("/tmp/b/x.colletprt"));
        assert_ne!(one, two);
        assert_eq!(one, work_folder(Path::new("/tmp/a/x.colletprt")));
    }

    #[test]
    fn a_package_that_would_unpack_to_far_more_than_its_size_is_refused() {
        let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
        let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
        zip.start_file("project.json", options).expect("starts");
        zip.write_all(b"{}").expect("writes");
        zip.start_file("huge.bin", options).expect("starts");
        let block = vec![0_u8; 1 << 20];
        for _ in 0..300 {
            zip.write_all(&block).expect("writes");
        }
        let bytes = zip.finish().expect("ends").into_inner();
        let target = std::env::temp_dir().join(format!("collet-bomb-{}", std::process::id()));
        let refused = unpack(&bytes, Path::new("x.colletprt"), &target).expect_err("refused");
        assert!(refused.to_string().contains("zip bomb"), "{refused}");
        assert!(!target.exists());
        assert!(texts(&bytes, Path::new("x.colletprt")).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn a_link_out_of_the_project_folder_is_found() {
        let dir = std::env::temp_dir().join(format!("collet-link-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let project = dir.join("p");
        std::fs::create_dir_all(project.join("parts")).expect("makes");
        std::os::unix::fs::symlink(project.join("parts"), project.join("inner")).expect("link");
        assert_eq!(link_out(&project), None);
        std::os::unix::fs::symlink(&dir, project.join("parts/out")).expect("link");
        assert_eq!(link_out(&project), Some(project.join("parts/out")));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
