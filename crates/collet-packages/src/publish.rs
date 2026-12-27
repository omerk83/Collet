//! Writing a registry's index from the packages in it, for whoever keeps one.

use std::collections::BTreeMap;
use std::path::Path;

use crate::{Entry, Error, INDEX, Index, MANIFEST, Manifest, io, sha256, valid_path};

/// Reads every `packages/<name>/<version>/` under `registry` and writes `index.json`. A version
/// that the old index lists with other content is refused: publish a new version instead.
pub fn write_index(registry: &Path) -> Result<Index, Error> {
    let path = registry.join(INDEX);
    let old = match std::fs::read(&path) {
        Ok(text) => Some(Index::parse(&text)?),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(Error::Io(path, e)),
    };
    let mut entries = Vec::new();
    let packages = registry.join("packages");
    for name in folders(&packages)? {
        for version in folders(&packages.join(&name))? {
            let folder = packages.join(&name).join(&version);
            let mut files = BTreeMap::new();
            collect(&folder, "", &mut files)?;
            let manifest_path = folder.join(MANIFEST);
            let manifest =
                Manifest::parse(&std::fs::read(&manifest_path).map_err(io(&manifest_path))?)?;
            if manifest.name != name || manifest.version != version {
                return Err(Error::Invalid(format!(
                    "{}: {MANIFEST} says {} {}",
                    folder.display(),
                    manifest.name,
                    manifest.version
                )));
            }
            let entry = Entry {
                name: name.clone(),
                version: version.clone(),
                kind: manifest.kind,
                description: manifest.description,
                files,
            };
            if let Some(before) = old.as_ref().and_then(|i| i.find(&name, Some(&version)))
                && before.files != entry.files
            {
                return Err(Error::Changed(format!(
                    "{name} {version} was published with other content; give it a new version"
                )));
            }
            entries.push(entry);
        }
    }
    let index = Index {
        format: 1,
        packages: entries,
    };
    let mut text =
        serde_json::to_string_pretty(&index).map_err(|e| Error::Invalid(e.to_string()))?;
    text.push('\n');
    // What install would refuse is refused here.
    Index::parse(text.as_bytes())?;
    std::fs::write(&path, text).map_err(io(&path))?;
    Ok(index)
}

fn folders(of: &Path) -> Result<Vec<String>, Error> {
    let mut names = Vec::new();
    for entry in std::fs::read_dir(of).map_err(io(of))? {
        let entry = entry.map_err(io(of))?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if entry.file_type().map_err(io(of))?.is_dir() && !name.starts_with('.') {
            names.push(name);
        }
    }
    names.sort();
    Ok(names)
}

fn collect(dir: &Path, prefix: &str, out: &mut BTreeMap<String, String>) -> Result<(), Error> {
    for entry in std::fs::read_dir(dir).map_err(io(dir))? {
        let entry = entry.map_err(io(dir))?;
        let name = format!("{prefix}{}", entry.file_name().to_string_lossy());
        if entry.file_type().map_err(io(dir))?.is_dir() {
            collect(&entry.path(), &format!("{name}/"), out)?;
        } else {
            if !valid_path(&name) {
                return Err(Error::Invalid(format!(
                    "{}: not a usable file name in a package",
                    entry.path().display()
                )));
            }
            let path = entry.path();
            out.insert(name, sha256(&std::fs::read(&path).map_err(io(&path))?));
        }
    }
    Ok(())
}
