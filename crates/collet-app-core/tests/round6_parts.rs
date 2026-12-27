//! the owner's two parts from the round 6 test notes (2026-11-16), as he saved them (the feature
//! files of `161126 test past r456.colletprt` and `... no2.colletprt`). Needs OpenCASCADE;
//! skipped without it unless `COLLET_REQUIRE_KERNELS` names it.
//!
//! - `round6-split-fillet`: a slot cuts a block into two bodies with the same face names, and
//!   a fillet picked on one of them (notes 5 and 6). Before round 8 the fillet ran on both
//!   halves and one came back as a solid that was not valid.
//! - `round6-cylinder-fillet`: a fillet on the edge where two cylinders meet, which runs off
//!   the end of a face (note 7). OpenCASCADE cannot build it; the message must not blame the
//!   radius.
#![allow(clippy::unwrap_used)]

use std::path::{Path, PathBuf};

use collet_app_core::{KernelChoice, Session};
use serde_json::Value;

fn copy(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), target).unwrap();
        }
    }
}

/// Rebuilds a copy of `name` (after `change` edited the copy) and returns the report.
fn rebuilt(name: &str, tag: &str, change: impl Fn(&Path)) -> Option<Value> {
    let data = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/data")
        .join(name);
    let dir = std::env::temp_dir().join(format!("collet-{name}-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    copy(&data, &dir);
    change(&dir);
    let mut session = Session::open(&dir).unwrap();
    if session.use_kernel(KernelChoice::Occt).is_err() {
        let required = std::env::var("COLLET_REQUIRE_KERNELS").unwrap_or_default();
        assert!(!required.split(',').any(|k| k.trim() == "occt"));
        eprintln!("skipped: this build has no OpenCASCADE kernel (see docs/building.md)");
        return None;
    }
    let report = session.rebuild();
    drop(session);
    let _ = std::fs::remove_dir_all(&dir);
    Some(report)
}

fn bodies(report: &Value) -> Vec<(String, f64, bool)> {
    report["parts"][0]["bodies"]
        .as_array()
        .unwrap()
        .iter()
        .map(|b| {
            (
                b["feature"].as_str().unwrap().to_owned(),
                b["volume"].as_f64().unwrap(),
                b["valid"].as_bool().unwrap(),
            )
        })
        .collect()
}

fn feature<'a>(report: &'a Value, name: &str) -> &'a Value {
    report["parts"][0]["features"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["name"] == name)
        .unwrap()
}

/// Each half of the block before the fillet, in cubic millimetres.
const HALF: f64 = 621.698;

#[test]
fn the_fillet_as_saved_fails_and_leaves_both_halves_alone() {
    let Some(report) = rebuilt("round6-split-fillet", "saved", |_| {}) else {
        return;
    };
    // Picks without a body still mean both halves (old files read as they did); on the second
    // half this fillet cannot be built, so the feature fails instead of breaking the body.
    assert_eq!(feature(&report, "Fillet1")["status"], "error");
    let bodies = bodies(&report);
    assert_eq!(bodies.len(), 2);
    for (_, volume, valid) in &bodies {
        assert!(*valid);
        assert!((volume - HALF).abs() < 0.01, "{volume}");
    }
}

#[test]
fn the_fillet_picked_on_one_half_leaves_the_other_alone() {
    let tag = |dir: &Path| {
        let file = dir.join("parts/part1/features/f_b7xqys7c.fillet.json");
        let mut fillet: Value =
            serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
        for edge in fillet["definition"]["edges"].as_array_mut().unwrap() {
            edge["body"] = serde_json::json!({"feature": "f_bmr8yt9h", "slot": 0});
        }
        std::fs::write(&file, serde_json::to_string(&fillet).unwrap()).unwrap();
    };
    let Some(report) = rebuilt("round6-split-fillet", "tagged", tag) else {
        return;
    };
    assert_eq!(feature(&report, "Fillet1")["status"], "built");
    let bodies = bodies(&report);
    assert_eq!(bodies.len(), 2);
    let picked = bodies.iter().find(|b| b.0 == "f_bmr8yt9h").unwrap();
    let other = bodies.iter().find(|b| b.0 != "f_bmr8yt9h").unwrap();
    assert!(picked.2 && other.2);
    // Rounding its outer edges takes material off the picked half only.
    assert!(picked.1 < HALF - 5.0, "{}", picked.1);
    assert!((other.1 - HALF).abs() < 0.01, "{}", other.1);
}

#[test]
fn the_fillet_that_runs_off_a_face_fails_without_blaming_the_radius() {
    let Some(report) = rebuilt("round6-cylinder-fillet", "saved", |_| {}) else {
        return;
    };
    let fillet = feature(&report, "Fillet3");
    assert_eq!(fillet["status"], "error");
    let message = fillet["message"].as_str().unwrap();
    assert!(message.contains("run off the end of a face"), "{message}");
    assert!(!message.contains("radius too large"), "{message}");
    let bodies = bodies(&report);
    assert_eq!(bodies.len(), 1);
    assert!(bodies[0].2);
}
