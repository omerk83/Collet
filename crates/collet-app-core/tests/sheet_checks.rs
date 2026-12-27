//! The sheet metal requirements on real parts. Needs OpenCASCADE; skipped without it unless
//! `COLLET_REQUIRE_KERNELS` names it.
#![allow(clippy::unwrap_used)]

use std::path::PathBuf;

use collet_app_core::{KernelChoice, Session};
use collet_commands::Actor;
use serde_json::{Value, json};

fn open(name: &str) -> Option<(Session, PathBuf, Value)> {
    let dir = std::env::temp_dir().join(format!("collet-checks-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let mut session = Session::create(&dir, "Sheet").unwrap();
    if session.use_kernel(KernelChoice::Occt).is_err() {
        let required = std::env::var("COLLET_REQUIRE_KERNELS").unwrap_or_default();
        assert!(
            !required.split(',').any(|k| k.trim() == "occt"),
            "COLLET_REQUIRE_KERNELS names occt, but this build does not have it"
        );
        eprintln!("skipped: this build has no OpenCASCADE kernel (see docs/building.md)");
        return None;
    }
    let part = run(&mut session, "part.create", json!({"name": "Sheet"}))["id"].clone();
    Some((session, dir, part))
}

fn run(session: &mut Session, command: &str, params: Value) -> Value {
    session
        .run(Actor::Cli, command, params)
        .unwrap_or_else(|e| panic!("{command}: {e}"))
}

fn feature(session: &mut Session, part: &Value, kind: &str, definition: Value) -> String {
    run(
        session,
        "feature.create",
        json!({"part": part, "type": kind, "definition": definition}),
    )["id"]
        .as_str()
        .unwrap()
        .to_owned()
}

/// A 100 x 60 plate, 2 thick, inside radius 3.
fn plate(session: &mut Session, part: &Value) -> String {
    let corners = [[0, 0], [100, 0], [100, 60], [0, 60]];
    let lines: Vec<Value> = (0..4)
        .map(|i| {
            json!({"id": format!("e_a{}", i + 1),
                   "line": {"from": corners[i], "to": corners[(i + 1) % 4]}})
        })
        .collect();
    let sketch = feature(
        session,
        part,
        "builtin/sketch",
        json!({"plane": {"datum": "XY"}, "entities": lines}),
    );
    feature(
        session,
        part,
        "builtin/base_flange",
        json!({"profile": {"sketch": sketch}, "thickness": "2 mm", "radius": "3 mm"}),
    )
}

/// A 20 mm edge flange on side `side` of the plate, the bend outside it.
fn flange(session: &mut Session, part: &Value, base: &str, side: usize) -> String {
    let edge = json!({"edge": {"between": [
        format!("{base}/cap-end"), format!("{base}/side/e_a{side}")]}});
    feature(
        session,
        part,
        "builtin/edge_flange",
        json!({"edge": [edge], "length": "20 mm", "position": "bend_outside"}),
    )
}

fn require(session: &mut Session, part: &Value, kind: &str, limit: f64) {
    run(
        session,
        "requirement.add",
        json!({"part": part, "name": kind, "kind": kind, "limit": limit}),
    );
}

/// The measured number and whether it passed.
fn row(session: &mut Session, kind: &str) -> (Option<f64>, bool) {
    let report = session.rebuild();
    let row = report["parts"][0]["requirements"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["name"] == kind)
        .unwrap_or_else(|| panic!("{report}"))
        .clone();
    (row["measured"].as_f64(), row["passed"].as_bool().unwrap())
}

fn near(a: Option<f64>, b: f64) {
    assert!(a.is_some_and(|a| (a - b).abs() < 1e-6), "{a:?} != {b}");
}

#[test]
fn a_bracket_is_checked_for_radius_and_flange() {
    let Some((mut session, dir, part)) = open("bracket") else {
        return;
    };
    let base = plate(&mut session, &part);
    flange(&mut session, &part, &base, 1);
    require(&mut session, &part, "bend_radius_above", 2.0);
    require(&mut session, &part, "flange_above", 12.0);
    require(&mut session, &part, "relief_above", 1.0);
    let (radius, met) = row(&mut session, "bend_radius_above");
    near(radius, 3.0);
    assert!(met);
    // 20 to the outer sharp, as the flange was asked for.
    let (leg, met) = row(&mut session, "flange_above");
    near(leg, 20.0);
    assert!(met);
    // One flange over the whole edge needs no relief.
    assert_eq!(row(&mut session, "relief_above"), (None, true));
    drop(session);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn two_flanges_that_meet_need_a_relief() {
    let Some((mut session, dir, part)) = open("corner") else {
        return;
    };
    let base = plate(&mut session, &part);
    let a = flange(&mut session, &part, &base, 1);
    let b = flange(&mut session, &part, &base, 2);
    require(&mut session, &part, "relief_above", 1.0);
    let (near_it, met) = row(&mut session, "relief_above");
    assert!(near_it.is_some_and(|d| d < 1e-6) && !met, "{near_it:?}");
    feature(
        &mut session,
        &part,
        "builtin/corner_relief",
        json!({"bends": [{"face": format!("{a}/side/e_inbend")},
                         {"face": format!("{b}/side/e_inbend")}],
               "relief_size": "6 mm"}),
    );
    // The notch's inner corner lies 3 from both bends.
    let (away, met) = row(&mut session, "relief_above");
    near(away, 3.0);
    assert!(met);
    drop(session);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_part_that_is_no_sheet_fails_the_sheet_checks() {
    let Some((mut session, dir, part)) = open("none") else {
        return;
    };
    require(&mut session, &part, "bend_radius_above", 1.0);
    assert_eq!(row(&mut session, "bend_radius_above"), (None, false));
    drop(session);
    let _ = std::fs::remove_dir_all(dir);
}
