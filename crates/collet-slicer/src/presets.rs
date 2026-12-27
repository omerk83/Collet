//! The three settings files of a slicing run (ADR-0043).
//!
//! OrcaSlicer's command line takes a preset as it is. A preset saved by the user holds only
//! what they changed and names its parent in `inherits`, which the command line cannot
//! follow without the app's own data folders. So each preset is flattened here: the parents
//! are read from the user's OrcaSlicer (never shipped with Collet) and merged, parent first.
//! A setting nobody chose gets a plain default of Collet's own.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use serde_json::{Map, Value, json};

use crate::{FLATPAK_ID, Launcher, SliceError, SlicerInstall};

/// Which of the three settings a file is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Machine,
    Process,
    Filament,
}

impl Kind {
    /// OrcaSlicer's word for it: the preset's `type` and its folder's name.
    pub(crate) fn key(self) -> &'static str {
        match self {
            Self::Machine => "machine",
            Self::Process => "process",
            Self::Filament => "filament",
        }
    }

    fn word(self) -> &'static str {
        match self {
            Self::Machine => "printer",
            Self::Process => "process",
            Self::Filament => "filament",
        }
    }
}

/// The vendor whose presets other vendors build on.
const SHARED_VENDOR: &str = "OrcaFilamentLibrary";
/// No preset chain is this long; a longer one goes in a circle.
const MAX_DEPTH: usize = 20;

/// The complete preset for `kind`: the file `chosen` with its parents merged in, or the
/// default when there is none.
pub(crate) fn preset(
    install: &SlicerInstall,
    kind: Kind,
    chosen: Option<&Path>,
) -> Result<Value, SliceError> {
    let mut map = match chosen {
        None => default_preset(kind),
        Some(file) => {
            let file = std::path::absolute(file)
                .map_err(|e| SliceError::Preset(format!("`{}`: {e}", file.display())))?;
            let roots = profile_roots(install, &file);
            let mut map = flatten(&file, kind, &roots, 0)?;
            let stated = map.get("type").and_then(Value::as_str);
            if let Some(stated) = stated
                && stated != kind.key()
            {
                return Err(SliceError::Preset(format!(
                    "`{}` is a {stated} preset, not a {} preset",
                    file.display(),
                    kind.word()
                )));
            }
            if !map.contains_key("name") {
                let stem = file.file_stem().unwrap_or_default().to_string_lossy();
                map.insert("name".into(), Value::String(stem.into_owned()));
            }
            map
        }
    };
    // The command line refuses a process that does not list the printer; an estimate with
    // the presets the user picked is wanted either way.
    for key in [
        "compatible_printers",
        "compatible_printers_condition",
        "compatible_prints",
        "compatible_prints_condition",
    ] {
        map.remove(key);
    }
    map.insert("type".into(), kind.key().into());
    map.insert("from".into(), "system".into());
    remove_secrets(&mut map);
    if kind == Kind::Machine {
        reset_extruder_each_layer(&mut map);
    }
    Ok(Value::Object(map))
}

/// Takes out the print host's address and credentials. A saved printer preset carries them,
/// and what is written for a run also ends up in the sliced file.
pub(crate) fn remove_secrets(map: &mut Map<String, Value>) {
    map.retain(|key, _| {
        let key = key.to_ascii_lowercase();
        !(key.starts_with("print_host")
            || key.starts_with("printhost")
            || ["apikey", "api_key", "password", "token"]
                .iter()
                .any(|word| key.contains(word)))
    });
}

/// With relative extrusion (OrcaSlicer's default) the slicer refuses settings whose layer
/// G-code does not reset the extruder.
fn reset_extruder_each_layer(map: &mut Map<String, Value>) {
    let relative = map
        .get("use_relative_e_distances")
        .is_none_or(|v| !matches!(v.as_str(), Some("0" | "false")) && v != &Value::Bool(false));
    let resets = ["before_layer_change_gcode", "layer_change_gcode"]
        .iter()
        .any(|key| {
            map.get(*key)
                .and_then(Value::as_str)
                .is_some_and(|g| g.contains("G92 E0"))
        });
    if relative && !resets {
        let gcode = map
            .get("layer_change_gcode")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let gcode = if gcode.is_empty() {
            "G92 E0".to_owned()
        } else {
            format!("{}\nG92 E0", gcode.trim_end())
        };
        map.insert("layer_change_gcode".into(), Value::String(gcode));
    }
}

/// A generic printer, process and PLA. The values are Collet's own, not a copy of a profile.
fn default_preset(kind: Kind) -> Map<String, Value> {
    let value = match kind {
        Kind::Machine => json!({
            "name": "Collet generic printer",
            "gcode_flavor": "marlin",
            "printable_area": ["0x0", "250x0", "250x250", "0x250"],
            "printable_height": "250",
            "nozzle_diameter": ["0.4"],
            "use_relative_e_distances": "0",
        }),
        Kind::Process => json!({
            "name": "Collet 0.2 mm",
            "layer_height": "0.2",
            "initial_layer_print_height": "0.2",
            "wall_loops": "2",
            "sparse_infill_density": "15%",
            "outer_wall_speed": "45",
            "inner_wall_speed": "60",
            "sparse_infill_speed": "100",
            "internal_solid_infill_speed": "80",
            "top_surface_speed": "40",
            "travel_speed": "150",
        }),
        Kind::Filament => json!({
            "name": "Collet PLA",
            "filament_type": ["PLA"],
            "filament_diameter": ["1.75"],
            "filament_density": ["1.24"],
        }),
    };
    match value {
        Value::Object(map) => map,
        _ => Map::new(),
    }
}

/// `file` with everything it inherits and includes.
fn flatten(
    file: &Path,
    kind: Kind,
    roots: &[PathBuf],
    depth: usize,
) -> Result<Map<String, Value>, SliceError> {
    let mut own = read(file)?;
    if depth >= MAX_DEPTH {
        return Err(SliceError::Preset(format!(
            "the presets `{}` inherits from go in a circle",
            file.display()
        )));
    }
    let mut parents: Vec<String> = Vec::new();
    if let Some(Value::String(name)) = own.remove("inherits")
        && !name.is_empty()
    {
        parents.push(name);
    }
    if let Some(Value::Array(names)) = own.remove("include") {
        parents.extend(names.iter().filter_map(Value::as_str).map(str::to_owned));
    }
    let mut map = Map::new();
    for name in parents {
        let parent = find(&name, kind, file, roots).ok_or_else(|| SliceError::MissingParent {
            kind: kind.word(),
            preset: file
                .file_stem()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned(),
            parent: name.clone(),
        })?;
        map.extend(flatten(&parent, kind, roots, depth + 1)?);
    }
    map.extend(own);
    Ok(map)
}

pub(crate) fn read(file: &Path) -> Result<Map<String, Value>, SliceError> {
    let fail = |why: String| SliceError::Preset(format!("`{}` {why}", file.display()));
    let bytes = std::fs::read(file).map_err(|e| fail(format!("could not be read: {e}")))?;
    let bytes = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&bytes);
    match serde_json::from_slice(bytes) {
        Ok(Value::Object(map)) => Ok(map),
        Ok(_) => Err(fail("is not an OrcaSlicer preset".into())),
        Err(e) => Err(fail(format!("is not an OrcaSlicer preset: {e}"))),
    }
}

/// The file of the preset called `name`, nearest first: the child's own vendor and folder,
/// then every vendor of every profile root.
fn find(name: &str, kind: Kind, child: &Path, roots: &[PathBuf]) -> Option<PathBuf> {
    let mut folders: Vec<PathBuf> = Vec::new();
    // `<root>/<Vendor>/<kind>/[more/]child.json`.
    if let Some(own_kind) = child
        .ancestors()
        .skip(1)
        .find(|a| a.file_name().is_some_and(|n| n == kind.key()))
    {
        folders.push(own_kind.to_owned());
    }
    folders.extend(child.parent().map(Path::to_owned));
    for root in roots {
        let mut vendors: Vec<PathBuf> = entries(root).into_iter().filter(|p| p.is_dir()).collect();
        vendors.sort_by_key(|v| {
            (
                v.file_name().is_none_or(|n| n != SHARED_VENDOR),
                v.to_path_buf(),
            )
        });
        folders.extend(vendors.into_iter().map(|v| v.join(kind.key())));
    }
    let mut seen = BTreeSet::new();
    folders.retain(|f| seen.insert(f.clone()));

    let wanted = format!("{name}.json");
    let named = |file: &Path| {
        read(file).is_ok_and(|m| {
            m.get("name")
                .and_then(Value::as_str)
                .is_none_or(|n| n == name)
        })
    };
    // Presets are saved as `<name>.json`; only if none is, read every file for its name.
    for folder in &folders {
        let found = json_files(folder).into_iter().find(|f| {
            f != child && f.file_name().is_some_and(|n| n == wanted.as_str()) && named(f)
        });
        if found.is_some() {
            return found;
        }
    }
    folders.iter().flat_map(|f| json_files(f)).find(|file| {
        file != child
            && read(file).is_ok_and(|m| m.get("name").and_then(Value::as_str) == Some(name))
    })
}

pub(crate) fn entries(dir: &Path) -> Vec<PathBuf> {
    let Ok(read) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut paths: Vec<PathBuf> = read.filter_map(Result::ok).map(|e| e.path()).collect();
    paths.sort();
    paths
}

/// The JSON files in `dir` and the folders below it.
pub(crate) fn json_files(dir: &Path) -> Vec<PathBuf> {
    let mut files = Vec::new();
    for path in entries(dir) {
        if path.is_dir() {
            files.extend(json_files(&path));
        } else if path.extension().is_some_and(|x| x == "json") {
            files.push(path);
        }
    }
    files
}

/// The folders that hold `<Vendor>/<kind>/*.json`: beside the chosen file, what the
/// installed OrcaSlicer ships, and what it downloaded into the user's data folder.
pub(crate) fn profile_roots(install: &SlicerInstall, file: &Path) -> Vec<PathBuf> {
    let mut roots: Vec<PathBuf> = Vec::new();
    for ancestor in file.ancestors() {
        match ancestor.file_name().and_then(|n| n.to_str()) {
            // `<data>/user/<id>/<kind>/x.json` goes with `<data>/system`.
            Some("user") => roots.extend(ancestor.parent().map(|p| p.join("system"))),
            Some("system" | "profiles") => roots.push(ancestor.to_owned()),
            _ => {}
        }
    }
    match &install.launcher {
        Launcher::Executable(exe) => {
            let exe = std::fs::canonicalize(exe).unwrap_or_else(|_| exe.clone());
            if let Some(dir) = exe.parent() {
                roots.push(dir.join("resources").join("profiles"));
                if let Some(above) = dir.parent() {
                    roots.push(above.join("resources").join("profiles"));
                    roots.push(above.join("share").join("OrcaSlicer").join("profiles"));
                }
            }
        }
        Launcher::MacApp(bundle) => roots.push(bundle.join("Contents/Resources/profiles")),
        Launcher::Flatpak => {}
    }
    let var = |name: &str| std::env::var_os(name).map(PathBuf::from);
    let home = var("HOME").or_else(|| var("USERPROFILE"));
    let data = [
        var("APPDATA"),
        home.as_ref().map(|h| h.join(".config")),
        home.as_ref().map(|h| h.join("Library/Application Support")),
        home.as_ref()
            .map(|h| h.join(".var/app").join(FLATPAK_ID).join("config")),
    ];
    roots.extend(
        data.into_iter()
            .flatten()
            .map(|d| d.join("OrcaSlicer").join("system")),
    );
    roots.retain(|r| r.is_dir());
    roots
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("collet-presets-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("temp dir");
        dir
    }

    fn write(path: PathBuf, text: &str) -> PathBuf {
        std::fs::create_dir_all(path.parent().expect("parent")).expect("folder");
        std::fs::write(&path, text).expect("written");
        path
    }

    fn install(dir: &Path) -> SlicerInstall {
        let exe = dir.join("app/orca-slicer");
        SlicerInstall {
            launcher: Launcher::Executable(exe.clone()),
            location: exe,
        }
    }

    #[test]
    fn a_saved_preset_gets_what_it_inherits_and_includes() {
        let dir = folder("chain");
        let vendor = dir.join("data/system/Prusa/machine");
        write(
            vendor.join("common.json"),
            r#"{"name":"common","gcode_flavor":"marlin","printable_height":"210",
                "before_layer_change_gcode":"G92 E0\n"}"#,
        );
        write(
            vendor.join("Start.json"),
            r#"{"name":"Start","machine_start_gcode":"G28"}"#,
        );
        write(
            vendor.join("MK3S 0.4.json"),
            r#"{"name":"MK3S 0.4","inherits":"common","include":["Start"],
                "nozzle_diameter":["0.4"]}"#,
        );
        // As OrcaSlicer saves it: no `type`, only what changed.
        let mine = write(
            dir.join("data/user/default/machine/Mine.json"),
            r#"{"from":"User","name":"Mine","inherits":"MK3S 0.4","printable_height":"200"}"#,
        );
        let got = preset(&install(&dir), Kind::Machine, Some(&mine)).expect("flattened");
        assert_eq!(got["name"], "Mine");
        assert_eq!(got["type"], "machine");
        assert_eq!(got["from"], "system");
        assert_eq!(got["printable_height"], "200");
        assert_eq!(got["gcode_flavor"], "marlin");
        assert_eq!(got["machine_start_gcode"], "G28");
        assert_eq!(got["nozzle_diameter"][0], "0.4");
        assert!(got.get("inherits").is_none() && got.get("include").is_none());
        // It already resets the extruder.
        assert!(got.get("layer_change_gcode").is_none());
    }

    #[test]
    fn a_vendor_parent_is_taken_from_the_same_vendor() {
        let dir = folder("vendor");
        for (vendor, speed) in [("Aaa", "1"), ("Bbb", "2")] {
            write(
                dir.join(format!(
                    "app/resources/profiles/{vendor}/process/common.json"
                )),
                &format!(r#"{{"name":"common","outer_wall_speed":"{speed}"}}"#),
            );
        }
        let child = write(
            dir.join("app/resources/profiles/Bbb/process/Fine.json"),
            r#"{"name":"Fine","inherits":"common","compatible_printers":["x"]}"#,
        );
        let got = preset(&install(&dir), Kind::Process, Some(&child)).expect("flattened");
        assert_eq!(got["outer_wall_speed"], "2");
        assert!(got.get("compatible_printers").is_none());
    }

    #[test]
    fn what_is_wrong_is_said_in_words() {
        let dir = folder("wrong");
        let orphan = write(
            dir.join("Orphan.json"),
            r#"{"name":"Orphan","inherits":"Gone"}"#,
        );
        let e = preset(&install(&dir), Kind::Filament, Some(&orphan))
            .expect_err("no parent")
            .to_string();
        assert!(e.contains("`Orphan` is built on `Gone`"), "{e}");
        let machine = write(dir.join("m.json"), r#"{"type":"machine","name":"m"}"#);
        let e = preset(&install(&dir), Kind::Process, Some(&machine))
            .expect_err("wrong slot")
            .to_string();
        assert!(
            e.contains("is a machine preset, not a process preset"),
            "{e}"
        );
    }

    #[test]
    fn defaults_are_complete_and_relative_extrusion_gets_its_reset() {
        let dir = folder("defaults");
        for kind in [Kind::Machine, Kind::Process, Kind::Filament] {
            let got = preset(&install(&dir), kind, None).expect("default");
            assert_eq!(got["type"], kind.key());
            assert!(got.get("layer_change_gcode").is_none(), "absolute E");
        }
        let bare = write(dir.join("bare.json"), r#"{"name":"bare"}"#);
        let got = preset(&install(&dir), Kind::Machine, Some(&bare)).expect("flattened");
        assert_eq!(got["layer_change_gcode"], "G92 E0");
    }
}
