//! What a registry and a package say about themselves.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::{Error, valid_name, valid_path, valid_version};

/// The registry's list of packages.
pub const INDEX: &str = "index.json";
/// A package's own description, one of its files.
pub const MANIFEST: &str = "package.json";

/// What a package holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// Feature scripts, installed into a project.
    Scripts,
    /// A plugin, installed for the user. It is a program, not sandboxed.
    Plugin,
}

/// A feature a script package declares, so that it can be named without running the script.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Feature {
    /// The script file.
    pub file: String,
    /// The feature's id, as the script declares it.
    pub id: String,
    /// The feature's version, as the script declares it.
    pub version: String,
}

/// `package.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Manifest {
    /// The package's name.
    pub name: String,
    /// Its version.
    pub version: String,
    /// Scripts or a plugin.
    pub kind: Kind,
    /// One sentence.
    #[serde(default)]
    pub description: String,
    /// An SPDX licence expression.
    #[serde(default)]
    pub license: String,
    /// What a script package provides.
    #[serde(default)]
    pub features: Vec<Feature>,
}

impl Manifest {
    /// Reads and checks a `package.json`.
    pub fn parse(bytes: &[u8]) -> Result<Manifest, Error> {
        let manifest: Manifest = serde_json::from_slice(bytes)
            .map_err(|e| Error::Invalid(format!("{MANIFEST}: {e}")))?;
        let bad = |what: &str| Error::Invalid(format!("{MANIFEST}: {what}"));
        if !valid_name(&manifest.name) {
            return Err(bad("`name` is not a package name"));
        }
        if !valid_version(&manifest.version) {
            return Err(bad("`version` must be three numbers"));
        }
        for feature in &manifest.features {
            if !valid_path(&feature.file) || !feature.file.ends_with(".ts") {
                return Err(bad("a feature's `file` must be a .ts file of the package"));
            }
            if !valid_name(&feature.id) || feature.version.contains(['/', '@']) {
                return Err(bad("a feature's `id` or `version` is not usable"));
            }
        }
        Ok(manifest)
    }
}

/// One version of one package, as the index lists it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    /// The package's name.
    pub name: String,
    /// The version.
    pub version: String,
    /// Scripts or a plugin.
    pub kind: Kind,
    /// One sentence.
    #[serde(default)]
    pub description: String,
    /// Every file, `/`-separated, with its SHA-256 in hex.
    pub files: BTreeMap<String, String>,
}

/// `index.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Index {
    /// The format of this file: 1.
    pub format: u32,
    /// Every version of every package.
    pub packages: Vec<Entry>,
}

impl Index {
    /// Reads and checks an index.
    pub fn parse(bytes: &[u8]) -> Result<Index, Error> {
        let index: Index =
            serde_json::from_slice(bytes).map_err(|e| Error::Invalid(format!("{INDEX}: {e}")))?;
        if index.format != 1 {
            return Err(Error::Invalid(format!(
                "{INDEX}: format {} is not one this Collet reads",
                index.format
            )));
        }
        for entry in &index.packages {
            let bad = |what: String| {
                Error::Invalid(format!("{INDEX}: {} {}: {what}", entry.name, entry.version))
            };
            if !valid_name(&entry.name) || !valid_version(&entry.version) {
                return Err(bad("not a usable name and version".to_owned()));
            }
            if !entry.files.contains_key(MANIFEST) {
                return Err(bad(format!("has no {MANIFEST}")));
            }
            // Two names that differ only in case are one file on Windows and macOS.
            let mut seen = std::collections::BTreeSet::new();
            for (path, hash) in &entry.files {
                if !valid_path(path) || !seen.insert(path.to_ascii_lowercase()) {
                    return Err(bad(format!("`{path}` is not a usable file name")));
                }
                if hash.len() != 64 || !hash.bytes().all(|b| b.is_ascii_hexdigit()) {
                    return Err(bad(format!("`{path}` has no SHA-256")));
                }
            }
        }
        Ok(index)
    }

    /// The version asked for, or the newest one.
    pub fn find(&self, name: &str, version: Option<&str>) -> Option<&Entry> {
        let numbers =
            |v: &str| -> Vec<u64> { v.split('.').filter_map(|p| p.parse().ok()).collect() };
        self.packages
            .iter()
            .filter(|e| e.name == name && version.is_none_or(|v| e.version == v))
            .max_by_key(|e| numbers(&e.version))
    }
}

/// SHA-256 in hex.
pub fn sha256(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// One hash for a set of files: of their names and hashes, in name order.
pub fn digest(files: &BTreeMap<String, String>) -> String {
    let mut text = String::new();
    for (path, hash) in files {
        text.push_str(path);
        text.push('\0');
        text.push_str(&hash.to_ascii_lowercase());
        text.push('\n');
    }
    sha256(text.as_bytes())
}
