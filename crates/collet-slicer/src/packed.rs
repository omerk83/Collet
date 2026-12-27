//! Presets whose parents OrcaSlicer keeps only in its packed profile caches
//! (`system/<vendor>.opc`, a binary format of its own). Those are not read here: the saved
//! preset is handed to OrcaSlicer with a copy of the caches, in a data folder of the run's
//! own, and OrcaSlicer resolves it as its window does.
//!
//! Only copies go there, with the print host's address and keys taken out.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use serde_json::{Map, Value};

use crate::SliceError;
use crate::presets::{Kind, entries, json_files, read, remove_secrets};

/// The extension of a packed vendor profile.
const PACKED: &str = "opc";

/// Whether any of `roots` holds a packed profile.
pub(crate) fn available(roots: &[PathBuf]) -> bool {
    roots
        .iter()
        .any(|root| entries(root).iter().any(|p| has_extension(p, PACKED)))
}

fn has_extension(path: &Path, extension: &str) -> bool {
    path.extension().is_some_and(|x| x == extension)
}

fn io(path: &Path, e: std::io::Error) -> SliceError {
    SliceError::Io(format!("`{}`: {e}", path.display()))
}

/// Puts the vendors of `roots` under `data/system`, the first root that has a vendor
/// winning, and the preset `file` with the saved presets it builds on under
/// `data/user/default/<kind>`. Returns the path of the preset's copy.
pub(crate) fn stage(
    kind: Kind,
    file: &Path,
    roots: &[PathBuf],
    data: &Path,
) -> Result<PathBuf, SliceError> {
    copy_vendors(roots, &data.join("system"))?;
    let folder = data.join("user").join("default").join(kind.key());
    std::fs::create_dir_all(&folder).map_err(|e| io(&folder, e))?;
    let siblings = file.parent().map(json_files).unwrap_or_default();
    let mut wanted = vec![file.to_owned()];
    let mut done = BTreeSet::new();
    let mut staged = None;
    while let Some(source) = wanted.pop() {
        if !done.insert(source.clone()) {
            continue;
        }
        let mut map = read(&source)?;
        // A parent that is also a saved preset comes along.
        if let Some(parent) = map.get("inherits").and_then(Value::as_str) {
            let found = siblings
                .iter()
                .find(|s| s.file_stem().is_some_and(|n| n == parent));
            wanted.extend(found.cloned());
        }
        prepare(&mut map, kind, &source);
        let name = source.file_name().unwrap_or_default();
        let target = folder.join(name);
        let text = format!("{:#}", Value::Object(map));
        std::fs::write(&target, text).map_err(|e| io(&target, e))?;
        staged.get_or_insert(target);
    }
    // `file` is read first, so there is one.
    staged.ok_or_else(|| SliceError::Preset(format!("`{}` could not be read", file.display())))
}

/// What a saved preset needs for the command line to take it.
fn prepare(map: &mut Map<String, Value>, kind: Kind, source: &Path) {
    remove_secrets(map);
    map.insert("type".into(), kind.key().into());
    map.entry("from").or_insert_with(|| "User".into());
    if !map.contains_key("name") {
        let stem = source.file_stem().unwrap_or_default().to_string_lossy();
        map.insert("name".into(), Value::String(stem.into_owned()));
    }
    // The command line refuses a process that does not list the printer; an estimate with
    // the presets the user picked is wanted either way.
    if kind != Kind::Machine {
        map.insert("compatible_printers".into(), Value::Array(Vec::new()));
        map.insert("compatible_printers_condition".into(), "".into());
    }
}

/// The packed profiles and manifests of every vendor, and the preset files of those that
/// are not packed.
fn copy_vendors(roots: &[PathBuf], system: &Path) -> Result<(), SliceError> {
    std::fs::create_dir_all(system).map_err(|e| io(system, e))?;
    let mut seen = BTreeSet::new();
    for root in roots {
        let found = entries(root);
        let vendors: BTreeSet<String> = found
            .iter()
            .filter(|p| has_extension(p, PACKED) || has_extension(p, "json"))
            .filter_map(|p| p.file_stem().and_then(|n| n.to_str()).map(str::to_owned))
            .collect();
        for vendor in vendors {
            if !seen.insert(vendor.clone()) {
                continue;
            }
            let packed = root.join(format!("{vendor}.{PACKED}"));
            let manifest = root.join(format!("{vendor}.json"));
            for source in [&packed, &manifest] {
                if source.is_file()
                    && let Some(name) = source.file_name()
                {
                    let target = system.join(name);
                    std::fs::copy(source, &target).map_err(|e| io(&target, e))?;
                }
            }
            if packed.is_file() {
                continue;
            }
            for kind in [Kind::Machine, Kind::Process, Kind::Filament] {
                let from = root.join(&vendor).join(kind.key());
                for source in json_files(&from) {
                    let Ok(below) = source.strip_prefix(root) else {
                        continue;
                    };
                    let target = system.join(below);
                    if let Some(parent) = target.parent() {
                        std::fs::create_dir_all(parent).map_err(|e| io(parent, e))?;
                    }
                    std::fs::copy(&source, &target).map_err(|e| io(&target, e))?;
                }
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("collet-packed-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("temp dir");
        dir
    }

    fn write(path: PathBuf, text: &str) -> PathBuf {
        std::fs::create_dir_all(path.parent().expect("parent")).expect("folder");
        std::fs::write(&path, text).expect("written");
        path
    }

    #[test]
    fn copies_keep_no_print_host_settings_and_bring_saved_parents() {
        let dir = folder("secrets");
        let system = dir.join("data/system");
        write(system.join("Prusa.opc"), "packed");
        write(system.join("Plain.json"), "{}");
        write(system.join("Plain/machine/a.json"), "{}");
        let user = dir.join("data/user/default/machine");
        write(
            user.join("Base.json"),
            r#"{"name":"Base","inherits":"Prusa MK3S","printhost_apikey":"SECRET1"}"#,
        );
        let mine = write(
            user.join("Mine.json"),
            r#"{"name":"Mine","inherits":"Base","print_host":"SECRET2",
                "printhost_password":"SECRET3","printer_token":"SECRET4"}"#,
        );
        assert!(available(std::slice::from_ref(&system)));
        let data = dir.join("run");
        let staged = stage(Kind::Machine, &mine, &[system], &data).expect("staged");
        assert_eq!(staged, data.join("user/default/machine/Mine.json"));
        assert!(data.join("system/Prusa.opc").is_file());
        assert!(data.join("system/Plain/machine/a.json").is_file());
        for name in ["Mine.json", "Base.json"] {
            let text = std::fs::read_to_string(data.join("user/default/machine").join(name))
                .expect("copy");
            assert!(!text.contains("SECRET"), "{text}");
            assert!(text.contains("\"type\": \"machine\""), "{text}");
        }
    }
}
