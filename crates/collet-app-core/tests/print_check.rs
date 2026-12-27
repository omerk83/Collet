//! `print.check` and `print.slice_estimate` through a real session on OpenCASCADE: a shelled
//! box against its closed forms. Skipped without a kernel.
#![allow(clippy::unwrap_used)]

use collet_app_core::{KernelChoice, Session};
use collet_commands::Actor;
use serde_json::{Value, json};

/// A project with one 40 x 30 x 20 box, or `None` without the kernel.
fn a_box(name: &str) -> Option<(Session, Value)> {
    if !KernelChoice::Occt.available() {
        let required = std::env::var("COLLET_REQUIRE_KERNELS").unwrap_or_default();
        assert!(!required.split(',').any(|k| k.trim() == "occt"));
        eprintln!("skipped: no OpenCASCADE kernel");
        return None;
    }
    let dir = std::env::temp_dir().join(format!("collet-print-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let mut session = Session::create(&dir, "Print").unwrap();
    session.use_kernel(KernelChoice::Occt).unwrap();
    let part = session
        .run(Actor::Cli, "part.create", json!({"name": "Box"}))
        .unwrap()["id"]
        .clone();
    let p = [[0, 0], [40, 0], [40, 30], [0, 30]];
    let lines: Vec<Value> = (0..4)
        .map(|i| json!({"id": format!("e_a{i}"), "line": {"from": p[i], "to": p[(i + 1) % 4]}}))
        .collect();
    let sketch = session
        .run(
            Actor::Cli,
            "feature.create",
            json!({"part": part, "type": "builtin/sketch",
                   "definition": {"plane": {"datum": "XY"}, "entities": lines}}),
        )
        .unwrap()["id"]
        .clone();
    session
        .run(
            Actor::Cli,
            "feature.create",
            json!({"part": part, "type": "builtin/extrude",
                   "definition": {"profile": {"sketch": sketch}, "depth": "20 mm"}}),
        )
        .unwrap();
    Some((session, part))
}

#[test]
fn a_box_is_thick_printable_and_fits() {
    let Some((mut session, _)) = a_box("check") else {
        return;
    };
    let r = session.run(Actor::Cli, "print.check", json!({})).unwrap();
    assert!((r["walls"]["thinnest"].as_f64().unwrap() - 20.0).abs() < 1e-6);
    assert_eq!(r["overhang"]["area"], json!(0.0));
    assert_eq!(r["bed"]["fits"], json!(true));
    let size = &r["bed"]["size"];
    assert!((size[0].as_f64().unwrap() - 40.0).abs() < 1e-6);
    // On a small bed, turned a quarter turn it still fits.
    let r = session
        .run(Actor::Cli, "print.check", json!({"bed": [35, 45, 25]}))
        .unwrap();
    assert_eq!(r["bed"]["fits"], json!(false));
    assert_eq!(r["bed"]["fits_turned"], json!(true));
    assert!(
        session
            .run(Actor::Cli, "print.check", json!({"overhang_angle": 120}))
            .is_err()
    );
}

/// The thinnest wall of a shelled box is the shell's thickness, and lying on its side the
/// inner ceiling needs support: a named face with a closed-form area.
#[test]
fn a_shelled_box_reports_the_wall_and_the_overhanging_face() {
    let Some((mut session, part)) = a_box("shell") else {
        return;
    };
    let top = session
        .display()
        .bodies
        .iter()
        .flat_map(|b| b.faces.iter())
        .find(|f| f.name.contains("end"))
        .map(|f| f.reference.clone())
        .unwrap();
    session
        .run(
            Actor::Cli,
            "feature.create",
            json!({"part": part, "type": "builtin/shell",
                   "definition": {"faces": [top], "thickness": "0.6 mm"}}),
        )
        .unwrap();
    let r = session.run(Actor::Cli, "print.check", json!({})).unwrap();
    assert!((r["walls"]["thinnest"].as_f64().unwrap() - 0.6).abs() < 1e-6);
    assert!(r["walls"]["thin_area"].as_f64().unwrap() > 1000.0);
    assert!(!r["walls"]["face"].as_str().unwrap().is_empty());
    // Open end up: nothing hangs. On its side, one inner wall hangs as a flat ceiling.
    assert_eq!(r["overhang"]["area"], json!(0.0));
    let r = session
        .run(Actor::Cli, "print.check", json!({"up": "x"}))
        .unwrap();
    let ceiling = &r["overhang"]["faces"][0];
    let area = ceiling["area"].as_f64().unwrap();
    assert!((area - (30.0 - 1.2) * (20.0 - 0.6)).abs() < 1e-6, "{area}");
    assert!((ceiling["angle"].as_f64().unwrap() - 90.0).abs() < 1e-6);
    assert!(!ceiling["face"].as_str().unwrap().is_empty());
}

/// The estimate runs the slicer it is given and reads what it wrote (a stand-in script; the
/// real OrcaSlicer is not available here).
#[cfg(unix)]
#[test]
fn an_estimate_slices_the_model_and_reads_the_result() {
    use std::os::unix::fs::PermissionsExt;
    let Some((mut session, _)) = a_box("slice") else {
        return;
    };
    let exe = std::env::temp_dir().join(format!("collet-fake-orca-{}", std::process::id()));
    std::fs::write(
        &exe,
        "#!/bin/sh\nprev=; for a in \"$@\"; do [ \"$prev\" = --outputdir ] && out=$a; prev=$a; done\n\
         test -s \"$a\" || exit 1\n\
         printf '; total filament used [g] = 7.5\\n; total estimated time: 1h 1m\\n' > \"$out/plate_1.gcode\"\n",
    )
    .unwrap();
    std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755)).unwrap();
    let install = collet_slicer::SlicerInstall {
        launcher: collet_slicer::Launcher::Executable(exe.clone()),
        location: exe,
    };
    let job = collet_app_core::printcheck::prepare(&mut session, json!({}), &[install]).unwrap();
    let r = job.run().unwrap();
    assert_eq!(r.time_s, Some(3660.0));
    assert_eq!(r.filament_g, Some(7.5));
    let none = collet_app_core::printcheck::prepare(&mut session, json!({}), &[]);
    assert!(none.is_err());
}

/// 40 x 30 x 20 with walls 0.9 and tops and bottoms 0.8: the shell's closed form, and the
/// mass at the default infill of 15 percent in PLA.
#[test]
fn a_box_weighs_its_shell_and_infill() {
    let Some((mut session, _)) = a_box("mass") else {
        return;
    };
    let r = session
        .run(Actor::Cli, "print.mass_estimate", json!({}))
        .unwrap();
    let number = |key: &str| r[key].as_f64().unwrap();
    let inside = (40.0 - 1.8) * (30.0 - 1.8) * (20.0 - 1.6);
    let shell = 24_000.0 - inside;
    assert!((number("volume") - 24_000.0).abs() < 1e-6);
    assert!((number("shell_volume") - shell).abs() < 0.005 * shell);
    let material = number("shell_volume") + 0.15 * (24_000.0 - number("shell_volume"));
    assert!((number("mass_g") - material * 1.24 / 1000.0).abs() < 1e-9);
    assert!((number("solid_mass_g") - 24.0 * 1.24).abs() < 1e-6);
    let full = session
        .run(Actor::Cli, "print.mass_estimate", json!({"infill": 100}))
        .unwrap();
    assert!((full["mass_g"].as_f64().unwrap() - 24.0 * 1.24).abs() < 1e-6);
    assert!(
        session
            .run(Actor::Cli, "print.mass_estimate", json!({"infill": 101}))
            .is_err()
    );
}
