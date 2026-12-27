//! `print.send_to_slicer` through a real session on OpenCASCADE: the file lands at its fixed
//! path, a second send replaces it with the same bytes, and body order and names are stable.
//! Skipped without a kernel unless `COLLET_REQUIRE_KERNELS` names it.
#![allow(clippy::unwrap_used)]

use std::io::Cursor;

use collet_app_core::{KernelChoice, Session};
use collet_commands::Actor;
use serde_json::{Value, json};

fn rect(prefix: &str, x: f64) -> Value {
    let p = [[x, 0.0], [x + 10.0, 0.0], [x + 10.0, 10.0], [x, 10.0]];
    json!(
        (0..4)
            .map(|i| json!({"id": format!("e_{prefix}{i}"),
            "line": {"from": p[i], "to": p[(i + 1) % 4]}}))
            .collect::<Vec<_>>()
    )
}

#[test]
fn two_sends_write_the_same_named_bodies_at_the_same_path() {
    let dir = std::env::temp_dir().join(format!("collet-slicer-send-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let mut session = Session::create(&dir, "Send").unwrap();
    if session.use_kernel(KernelChoice::Occt).is_err() {
        let required = std::env::var("COLLET_REQUIRE_KERNELS").unwrap_or_default();
        assert!(!required.split(',').any(|k| k.trim() == "occt"));
        eprintln!("skipped: this build has no OpenCASCADE kernel (see docs/building.md)");
        return;
    }
    let part = session
        .run(Actor::Cli, "part.create", json!({"name": "Bracket"}))
        .unwrap()["id"]
        .clone();
    for (i, x) in [0.0, 20.0].into_iter().enumerate() {
        let sketch = session
            .run(
                Actor::Cli,
                "feature.create",
                json!({"part": part, "type": "builtin/sketch",
                       "definition": {"plane": {"datum": "XY"}, "entities": rect(&format!("s{i}"), x)}}),
            )
            .unwrap()["id"]
            .clone();
        let feature = session
            .run(
                Actor::Cli,
                "feature.create",
                json!({"part": part, "type": "builtin/extrude",
                       "definition": {"profile": {"sketch": sketch}, "depth": "5 mm", "operation": "new"}}),
            )
            .unwrap()["id"]
            .clone();
        session
            .run(
                Actor::Cli,
                "body.rename",
                json!({"part": part, "feature": feature, "name": format!("Body {i}")}),
            )
            .unwrap();
    }

    let first = session
        .run(
            Actor::Cli,
            "print.send_to_slicer",
            json!({"part": part, "format": "3mf"}),
        )
        .unwrap();
    assert_eq!(first["replaced"], false);
    let path = first["path"].as_str().unwrap().to_owned();
    assert!(
        path.ends_with(".collet/slicer/Bracket.3mf")
            || path.ends_with(r".collet\slicer\Bracket.3mf")
    );
    let bytes = std::fs::read(&path).unwrap();

    let second = session
        .run(
            Actor::Cli,
            "print.send_to_slicer",
            json!({"part": part, "format": "3mf"}),
        )
        .unwrap();
    assert_eq!(second["replaced"], true);
    assert_eq!(second["path"], first["path"]);
    assert_eq!(std::fs::read(&path).unwrap(), bytes, "same file twice");

    let models = threemf::read(Cursor::new(bytes)).unwrap();
    let names: Vec<&str> = models[0]
        .resources
        .object
        .iter()
        .map(|o| o.name.as_deref().unwrap())
        .collect();
    assert_eq!(names, ["Body 0", "Body 1"]);
}

/// The default file is STEP; read back, it is the same solids with the same volume.
#[test]
fn the_default_send_is_a_step_file_that_comes_back_with_the_same_volume() {
    let dir = std::env::temp_dir().join(format!("collet-slicer-step-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let mut session = Session::create(&dir, "Send").unwrap();
    if session.use_kernel(KernelChoice::Occt).is_err() {
        let required = std::env::var("COLLET_REQUIRE_KERNELS").unwrap_or_default();
        assert!(!required.split(',').any(|k| k.trim() == "occt"));
        eprintln!("skipped: this build has no OpenCASCADE kernel (see docs/building.md)");
        return;
    }
    let part = session
        .run(Actor::Cli, "part.create", json!({"name": "Bracket"}))
        .unwrap()["id"]
        .clone();
    for (i, x) in [0.0, 20.0].into_iter().enumerate() {
        let sketch = session
            .run(
                Actor::Cli,
                "feature.create",
                json!({"part": part, "type": "builtin/sketch",
                       "definition": {"plane": {"datum": "XY"}, "entities": rect(&format!("s{i}"), x)}}),
            )
            .unwrap()["id"]
            .clone();
        session
            .run(
                Actor::Cli,
                "feature.create",
                json!({"part": part, "type": "builtin/extrude",
                       "definition": {"profile": {"sketch": sketch}, "depth": "5 mm", "operation": "new"}}),
            )
            .unwrap();
    }
    let sent = session
        .run(Actor::Cli, "print.send_to_slicer", json!({"part": part}))
        .unwrap();
    assert_eq!(sent["format"], "step");
    let path = sent["path"].as_str().unwrap().to_owned();
    assert!(
        path.ends_with(".collet/slicer/Bracket.step")
            || path.ends_with(r".collet\slicer\Bracket.step")
    );
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.starts_with("ISO-10303-21;"));

    let back_dir = std::env::temp_dir().join(format!("collet-slicer-back-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&back_dir);
    let mut back = Session::create(&back_dir, "Back").unwrap();
    back.use_kernel(KernelChoice::Occt).unwrap();
    let target = back
        .run(Actor::Cli, "part.create", json!({"name": "Back"}))
        .unwrap()["id"]
        .clone();
    back.run(
        Actor::Cli,
        "part.import_step",
        json!({"part": target, "path": path}),
    )
    .unwrap();
    let report = back.rebuild();
    let volume: f64 = report["parts"][0]["bodies"]
        .as_array()
        .unwrap()
        .iter()
        .map(|b| b["volume"].as_f64().unwrap())
        .sum();
    assert!((volume - 1000.0).abs() < 1e-6, "volume {volume}");
}

/// A body the kernel calls invalid is named, and nothing is written (mock kernel: a prism
/// deeper than 100 m).
#[test]
fn an_invalid_body_is_named_and_nothing_is_written() {
    let dir = std::env::temp_dir().join(format!("collet-slicer-bad-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let mut session = Session::create(&dir, "Send").unwrap();
    session.use_kernel(KernelChoice::Mock).unwrap();
    let part = session
        .run(Actor::Cli, "part.create", json!({"name": "Bracket"}))
        .unwrap()["id"]
        .clone();
    let sketch = session
        .run(
            Actor::Cli,
            "feature.create",
            json!({"part": part, "type": "builtin/sketch",
                   "definition": {"plane": {"datum": "XY"}, "entities": rect("s", 0.0)}}),
        )
        .unwrap()["id"]
        .clone();
    session
        .run(
            Actor::Cli,
            "feature.create",
            json!({"part": part, "type": "builtin/extrude", "name": "Tall",
                   "definition": {"profile": {"sketch": sketch}, "depth": "200000 mm"}}),
        )
        .unwrap();
    for format in ["step", "3mf"] {
        let error = session
            .run(
                Actor::Cli,
                "print.send_to_slicer",
                json!({"part": part, "format": format}),
            )
            .unwrap_err()
            .to_string();
        assert!(error.contains("not a valid solid"), "{error}");
        assert!(error.contains("Tall"), "{error}");
    }
    assert!(!dir.join(".collet").join("slicer").exists());
    let found = collet_app_core::export::first_invalid(&mut session, None)
        .unwrap()
        .unwrap();
    assert_eq!(found.feature_name, "Tall");
}
