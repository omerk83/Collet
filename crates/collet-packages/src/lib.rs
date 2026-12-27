//! Packages of scripts or of a plugin, installed from a registry (task 24-1, ADR-0066).
//!
//! A **registry** is a tree of static files: `index.json` and, for each version of a package,
//! `packages/<name>/<version>/`. It is normally a git repository, read either from a checkout
//! (a folder) or over HTTPS from wherever the host serves its files. Where it is, is the
//! person's setting; Collet ships with none.
//!
//! The index names every file of a version with its SHA-256. [`install`] refuses a download
//! that differs, and records the hashes beside what it installed, in [`LOCK`]. [`verify`]
//! compares the folder with that record, so a package that was changed afterwards is noticed
//! and not run. A recorded hash shows change, not who wrote a package: whether to run it is a
//! separate question, answered by [`Allowed`] on each computer.

mod allowed;
mod index;
mod install;
mod location;
mod publish;

use std::path::{Path, PathBuf};

pub use allowed::{ALLOWED_FILE, Allowed, config_folder, registry_setting};
pub use index::{Entry, Feature, INDEX, Index, Kind, MANIFEST, Manifest, digest, sha256};
pub use install::{Installed, LOCK, Lock, Problem, install, installed, remove, verify};
pub use location::Location;
pub use publish::write_index;

/// Why something could not be done with a package.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// A file or folder could not be read or written.
    #[error("{0}: {1}")]
    Io(PathBuf, std::io::Error),
    /// The registry could not be reached.
    #[error("{0}")]
    Fetch(String),
    /// Something in the registry or a record is not usable.
    #[error("{0}")]
    Invalid(String),
    /// What was fetched is not what the registry says it is.
    #[error("{0}")]
    Changed(String),
}

fn io(path: &Path) -> impl FnOnce(std::io::Error) -> Error {
    let path = path.to_owned();
    move |e| Error::Io(path, e)
}

/// A package's name: `[a-z0-9-]`, at most 64. `project` and `std` are Collet's own.
pub fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && !matches!(name, "project" | "std" | "script" | "script-edits")
        && !name.starts_with('-')
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

/// A version: three numbers, such as `1.0.2`.
pub fn valid_version(version: &str) -> bool {
    let parts: Vec<&str> = version.split('.').collect();
    parts.len() == 3
        && parts
            .iter()
            .all(|p| !p.is_empty() && p.len() <= 8 && p.bytes().all(|b| b.is_ascii_digit()))
}

/// A file inside a package: relative, `/`-separated, plain names. Nothing that could leave the
/// package's folder or that a file system treats specially, on any platform.
pub fn valid_path(path: &str) -> bool {
    const RESERVED: [&str; 8] = [
        "con", "prn", "aux", "nul", "com", "lpt", "conin$", "conout$",
    ];
    path.len() <= 200
        && path.split('/').all(|part| {
            let stem = part
                .split('.')
                .next()
                .unwrap_or_default()
                .to_ascii_lowercase();
            let reserved = RESERVED.iter().any(|r| {
                stem == *r
                    || (matches!(*r, "com" | "lpt")
                        && stem.len() == 4
                        && stem.starts_with(r)
                        && stem.ends_with(|c: char| c.is_ascii_digit()))
            });
            !part.is_empty()
                && !part.starts_with('.')
                && !part.ends_with('.')
                && !reserved
                && part
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_versions_and_paths() {
        assert!(valid_name("hex-nut"));
        for bad in ["", "Project", "project", "std", "a b", "../a", "-a", "a_b"] {
            assert!(!valid_name(bad), "{bad}");
        }
        assert!(valid_version("1.0.12"));
        for bad in ["1.0", "1.0.x", "1..0", "../1.0.0", "1.0.0-rc"] {
            assert!(!valid_version(bad), "{bad}");
        }
        for good in ["a.ts", "bin/tool.exe", "README.md", "comet.ts"] {
            assert!(valid_path(good), "{good}");
        }
        for bad in [
            "",
            "/a",
            "a/",
            "a//b",
            "..",
            "../a",
            "a/../b",
            "a\\b",
            "c:x",
            ".hidden",
            "con",
            "com1.ts",
            "a/NUL.txt",
            "a.",
            "a b",
        ] {
            assert!(!valid_path(bad), "{bad}");
        }
    }
}
