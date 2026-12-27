//! Slicing with a real OrcaSlicer: a stand-in cannot tell whether OrcaSlicer accepts the
//! settings it is given. Set `COLLET_ORCA` to the executable to run these; without it they
//! say that they were skipped.

use std::path::{Path, PathBuf};
use std::time::Duration;

use collet_slicer::{Launcher, SliceRequest, SlicerInstall, slice};

fn orca() -> Option<SlicerInstall> {
    let Some(exe) = std::env::var_os("COLLET_ORCA").map(PathBuf::from) else {
        eprintln!("skipped: COLLET_ORCA is not set");
        return None;
    };
    Some(SlicerInstall {
        launcher: Launcher::Executable(exe.clone()),
        location: exe,
    })
}

/// A 3MF of a 40 x 20 x 10 mm block.
fn block(path: &Path) {
    use std::io::Write as _;
    let mut vertices = String::new();
    for i in 0..8 {
        let size = |bit: usize, size: u32| if i & bit == 0 { 0 } else { size };
        vertices.push_str(&format!(
            r#"<vertex x="{}" y="{}" z="{}"/>"#,
            size(1, 40),
            size(2, 20),
            size(4, 10)
        ));
    }
    let triangles: String = [
        [0, 2, 1],
        [1, 2, 3],
        [4, 5, 6],
        [5, 7, 6],
        [0, 1, 4],
        [1, 5, 4],
        [2, 6, 3],
        [3, 6, 7],
        [0, 4, 2],
        [2, 4, 6],
        [1, 3, 5],
        [3, 7, 5],
    ]
    .iter()
    .map(|[a, b, c]| format!(r#"<triangle v1="{a}" v2="{b}" v3="{c}"/>"#))
    .collect();
    let model = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><model unit="millimeter" xmlns="http://schemas.microsoft.com/3dmanufacturing/core/2015/02"><resources><object id="1" type="model"><mesh><vertices>{vertices}</vertices><triangles>{triangles}</triangles></mesh></object></resources><build><item objectid="1"/></build></model>"#
    );
    let mut zip = zip::ZipWriter::new(std::fs::File::create(path).expect("file"));
    let options = zip::write::SimpleFileOptions::default();
    for (name, text) in [
        (
            "[Content_Types].xml",
            r#"<?xml version="1.0" encoding="UTF-8"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="model" ContentType="application/vnd.ms-package.3dmanufacturing-3dmodel+xml"/></Types>"#,
        ),
        (
            "_rels/.rels",
            r#"<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Target="/3D/3dmodel.model" Id="rel0" Type="http://schemas.microsoft.com/3dmanufacturing/2013/01/3dmodel"/></Relationships>"#,
        ),
        ("3D/3dmodel.model", model.as_str()),
    ] {
        zip.start_file(name, options).expect("entry");
        zip.write_all(text.as_bytes()).expect("written");
    }
    zip.finish().expect("closed");
}

fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("collet-orca-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    block(&dir.join("block.3mf"));
    dir
}

fn request(dir: &Path) -> SliceRequest {
    SliceRequest {
        model: dir.join("block.3mf"),
        out_dir: dir.join("out"),
        machine: None,
        process: None,
        filament: None,
        time_limit: Duration::from_secs(120),
    }
}

/// A preset as OrcaSlicer saves it: only what changed, and the parent's name.
fn saved(dir: &Path, kind: &str, parent: &str) -> PathBuf {
    let folder = dir.join("user/default").join(kind);
    std::fs::create_dir_all(&folder).expect("folder");
    let path = folder.join(format!("My {kind}.json"));
    let text = format!(
        r#"{{"from":"User","inherits":"{parent}","name":"My {kind}","version":"2.0.0.0"}}"#
    );
    std::fs::write(&path, text).expect("written");
    path
}

fn sliced(install: &SlicerInstall, request: &SliceRequest) {
    let report = slice(install, request).unwrap_or_else(|e| panic!("{e}"));
    let time = report.time_s.expect("print time");
    let grams = report.filament_g.expect("filament");
    assert!((60.0..7200.0).contains(&time), "{time} s");
    assert!((1.0..15.0).contains(&grams), "{grams} g");
}

#[test]
fn the_defaults_slice() {
    let Some(install) = orca() else { return };
    let dir = folder("defaults");
    sliced(&install, &request(&dir));
}

#[test]
fn saved_presets_that_inherit_from_system_presets_slice() {
    let Some(install) = orca() else { return };
    let dir = folder("saved");
    let mut run = request(&dir);
    run.machine = Some(saved(&dir, "machine", "Prusa MK3S 0.4 nozzle"));
    run.process = Some(saved(&dir, "process", "0.20mm Speed @MK3S 0.4"));
    run.filament = Some(saved(&dir, "filament", "Generic PLA @System"));
    sliced(&install, &run);
    // One preset chosen, the others left out.
    let dir = folder("one");
    let mut run = request(&dir);
    run.process = Some(saved(&dir, "process", "0.20mm Speed @MK3S 0.4"));
    sliced(&install, &run);
}

/// Every byte under `dir`, with the entries of any 3MF unpacked.
#[cfg(unix)]
fn everything_in(dir: &Path) -> String {
    use std::io::Read as _;
    let mut all = String::new();
    for entry in std::fs::read_dir(dir).expect("folder") {
        let path = entry.expect("entry").path();
        if path.is_dir() {
            all.push_str(&everything_in(&path));
            continue;
        }
        all.push_str(&String::from_utf8_lossy(
            &std::fs::read(&path).expect("file"),
        ));
        if let Ok(mut zip) = zip::ZipArchive::new(std::fs::File::open(&path).expect("file")) {
            for i in 0..zip.len() {
                let mut bytes = Vec::new();
                zip.by_index(i)
                    .expect("entry")
                    .read_to_end(&mut bytes)
                    .expect("unpacked");
                all.push_str(&String::from_utf8_lossy(&bytes));
            }
        }
    }
    all
}

/// An installation whose profiles are all packed, as a release build of OrcaSlicer leaves
/// them (2.5.4 and later): `COLLET_ORCA_PACKED` is a folder of `<vendor>.opc` files (Prusa, Creality and the
/// filament library), made by OrcaSlicer's `generate_system_cache`.
#[cfg(unix)]
#[test]
fn saved_presets_with_packed_parents_slice_and_keep_no_print_host_key() {
    use std::os::unix::fs::PermissionsExt as _;
    let Some(install) = orca() else { return };
    let Some(packed) = std::env::var_os("COLLET_ORCA_PACKED").map(PathBuf::from) else {
        eprintln!("skipped: COLLET_ORCA_PACKED is not set");
        return;
    };
    let dir = folder("packed");
    std::fs::create_dir_all(dir.join("system")).expect("folder");
    for entry in std::fs::read_dir(packed).expect("packed profiles") {
        let path = entry.expect("entry").path();
        if path.extension().is_some_and(|x| x == "opc") {
            let name = path.file_name().expect("name");
            std::fs::copy(&path, dir.join("system").join(name)).expect("copied");
        }
    }
    // Started through a script, so that Collet sees no profiles beside the program.
    let script = dir.join("orca");
    let Launcher::Executable(real) = &install.launcher else {
        return;
    };
    std::fs::write(
        &script,
        format!("#!/bin/sh\nexec '{}' \"$@\"\n", real.display()),
    )
    .expect("script");
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).expect("mode");
    let install = SlicerInstall {
        launcher: Launcher::Executable(script.clone()),
        location: script,
    };
    let mut run = request(&dir);
    let machine = saved(&dir, "machine", "Prusa MK3S 0.4 nozzle");
    let text = std::fs::read_to_string(&machine).expect("preset").replace(
        r#""from":"User""#,
        r#""from":"User","print_host":"host-SECRET","printhost_apikey":"key-SECRET""#,
    );
    std::fs::write(&machine, text).expect("written");
    run.machine = Some(machine);
    run.process = Some(saved(&dir, "process", "0.15mm Speed @MK3S"));
    run.filament = Some(saved(
        &dir,
        "filament",
        "Creality Hyper PLA @Ender-5Max-all",
    ));
    sliced(&install, &run);
    let out = everything_in(&run.out_dir);
    // The parents' values arrived: the process's layer height and the printer's model.
    assert!(out.contains("; layer_height = 0.15"), "process parent");
    assert!(out.contains("MK3S"), "printer parent");
    assert!(!out.contains("SECRET"));
}
