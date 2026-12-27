//! Print numbers as requirements (15-4b): a box against its closed forms, and print time and
//! filament from a stand-in slicer. Skipped without a kernel.
#![allow(clippy::unwrap_used)]

use collet_app_core::{KernelChoice, Session};
use collet_commands::Actor;
use serde_json::{Value, json};

fn row<'a>(report: &'a Value, name: &str) -> &'a Value {
    report["parts"][0]["requirements"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["name"] == name)
        .unwrap()
}

#[test]
fn print_numbers_pass_and_fail_against_the_limit() {
    if !KernelChoice::Occt.available() {
        let required = std::env::var("COLLET_REQUIRE_KERNELS").unwrap_or_default();
        assert!(!required.split(',').any(|k| k.trim() == "occt"));
        eprintln!("skipped: no OpenCASCADE kernel");
        return;
    }
    let dir = std::env::temp_dir().join(format!("collet-print-req-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let mut session = Session::create(&dir, "Req").unwrap();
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
    let pad = session
        .run(
            Actor::Cli,
            "feature.create",
            json!({"part": part, "type": "builtin/extrude",
                   "definition": {"profile": {"sketch": sketch}, "depth": "20 mm"}}),
        )
        .unwrap()["id"]
        .clone();
    for (name, kind, limit) in [
        ("overhang", "overhang_below", 0.0),
        ("wall", "wall_above", 0.8),
        ("wide", "footprint_below", 40.0),
        ("low", "height_below", 15.0),
        ("time", "print_time_below", 90.0),
        ("spool", "filament_below", 5.0),
    ] {
        session
            .run(
                Actor::Cli,
                "requirement.add",
                json!({"part": part, "name": name, "kind": kind, "limit": limit}),
            )
            .unwrap();
    }
    let report = session.rebuild();
    for (name, measured, passed) in [
        ("overhang", 0.0, true),
        ("wall", 20.0, true),
        ("wide", 40.0, true),
        ("low", 20.0, false),
    ] {
        let r = row(&report, name);
        assert!(
            (r["measured"].as_f64().unwrap() - measured).abs() < 1e-6,
            "{r}"
        );
        assert_eq!(r["passed"], json!(passed), "{r}");
    }
    // Nothing was sliced yet.
    assert_eq!(row(&report, "time")["measured"], json!(null));
    assert_eq!(row(&report, "time")["passed"], json!(false));

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let exe = std::env::temp_dir().join(format!("collet-req-orca-{}", std::process::id()));
        std::fs::write(
            &exe,
            "#!/bin/sh\nprev=; for a in \"$@\"; do [ \"$prev\" = --outputdir ] && out=$a; prev=$a; done\n\
             printf '; total filament used [g] = 7.5\\n; total estimated time: 1h 1m\\n' > \"$out/plate_1.gcode\"\n",
        )
        .unwrap();
        std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755)).unwrap();
        let install = collet_slicer::SlicerInstall {
            launcher: collet_slicer::Launcher::Executable(exe.clone()),
            location: exe,
        };
        let job =
            collet_app_core::printcheck::prepare(&mut session, json!({}), &[install]).unwrap();
        let result = job.run().unwrap();
        job.record(&mut session, &result);
        let report = session.rebuild();
        assert_eq!(row(&report, "time")["measured"], json!(61.0));
        assert_eq!(row(&report, "time")["passed"], json!(true));
        assert_eq!(row(&report, "spool")["passed"], json!(false));
        // A deeper pad is another model: the estimate no longer speaks for it.
        session
            .run(
                Actor::Cli,
                "feature.edit",
                json!({"part": part, "id": pad, "definition": {"profile": {"sketch": sketch}, "depth": "25 mm"}}),
            )
            .unwrap();
        assert_eq!(row(&session.rebuild(), "time")["measured"], json!(null));
    }
}
