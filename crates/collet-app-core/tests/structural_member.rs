//! Structural members against closed forms. Needs OpenCASCADE; skipped without it unless
//! `COLLET_REQUIRE_KERNELS` names it.
#![allow(clippy::unwrap_used)]

use std::f64::consts::PI;
use std::path::PathBuf;

use collet_app_core::{KernelChoice, Session};
use collet_commands::Actor;
use serde_json::{Value, json};

fn open(name: &str) -> Option<(Session, PathBuf, Value)> {
    let dir = std::env::temp_dir().join(format!("collet-weld-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let mut session = Session::create(&dir, "Frame").unwrap();
    if session.use_kernel(KernelChoice::Occt).is_err() {
        let required = std::env::var("COLLET_REQUIRE_KERNELS").unwrap_or_default();
        assert!(
            !required.split(',').any(|k| k.trim() == "occt"),
            "COLLET_REQUIRE_KERNELS names occt, but this build does not have it"
        );
        eprintln!("skipped: this build has no OpenCASCADE kernel (see docs/building.md)");
        return None;
    }
    let part = run(&mut session, "part.create", json!({"name": "Frame"}))["id"].clone();
    Some((session, dir, part))
}

fn run(session: &mut Session, command: &str, params: Value) -> Value {
    session
        .run(Actor::Cli, command, params)
        .unwrap_or_else(|e| panic!("{command}: {e}"))
}

/// A sketch on XY with the lines `e_a1`, `e_a2`, ... between the points given.
fn sketch(session: &mut Session, part: &Value, lines: &[[[f64; 2]; 2]]) -> Value {
    let entities: Vec<Value> = lines
        .iter()
        .zip(1..)
        .map(|([from, to], i)| json!({"id": format!("e_a{i}"), "line": {"from": from, "to": to}}))
        .collect();
    run(
        session,
        "feature.create",
        json!({"part": part, "type": "builtin/sketch",
               "definition": {"plane": {"datum": "XY"}, "entities": entities}}),
    )["id"]
        .clone()
}

/// Adds the members and returns each body's volume, in body order.
fn members(session: &mut Session, part: &Value, mut definition: Value, path: &Value) -> Vec<f64> {
    definition["path"] = json!({"sketch": path});
    run(
        session,
        "feature.create",
        json!({"part": part, "type": "builtin/structural_member", "definition": definition}),
    );
    let state = session.rebuild()["parts"][0].clone();
    assert_eq!(state["clean"], true, "{state}");
    state["bodies"]
        .as_array()
        .unwrap()
        .iter()
        .map(|b| {
            assert_eq!(b["valid"], true, "{b}");
            b["volume"].as_f64().unwrap()
        })
        .collect()
}

fn close(got: &[f64], wanted: &[f64]) {
    assert_eq!(got.len(), wanted.len(), "{got:?}");
    for (g, w) in got.iter().zip(wanted) {
        assert!((g / w - 1.0).abs() < 1e-6, "{got:?} against {wanted:?}");
    }
}

/// The area of SHS 40x40x3 (outer radius 6, inner 3).
fn shs() -> f64 {
    444.0 - (4.0 - PI) * 27.0
}

const FRAME: [[[f64; 2]; 2]; 4] = [
    [[0.0, 0.0], [400.0, 0.0]],
    [[400.0, 0.0], [400.0, 300.0]],
    [[400.0, 300.0], [0.0, 300.0]],
    [[0.0, 300.0], [0.0, 0.0]],
];

#[test]
fn a_mitred_frame_has_the_volume_of_its_centre_lines() {
    let Some((mut session, dir, part)) = open("miter") else {
        return;
    };
    let path = sketch(&mut session, &part, &FRAME);
    let got = members(&mut session, &part, json!({"size": "SHS 40x40x3"}), &path);
    close(&got, &[400.0, 300.0, 400.0, 300.0].map(|l| l * shs()));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn butt_corners_run_one_member_through() {
    for (corner, lengths) in [
        // The line drawn first runs through: the bottom at both its ends.
        ("butt1", [440.0, 300.0, 400.0, 260.0]),
        ("butt2", [360.0, 300.0, 400.0, 340.0]),
        // Square at the point: every member as long as its line.
        ("none", [400.0, 300.0, 400.0, 300.0]),
    ] {
        let Some((mut session, dir, part)) = open(corner) else {
            return;
        };
        let path = sketch(&mut session, &part, &FRAME);
        let definition = json!({"size": "SHS 40x40x3", "corner": corner});
        let got = members(&mut session, &part, definition, &path);
        close(&got, &lengths.map(|l| l * shs()));
        let _ = std::fs::remove_dir_all(dir);
    }
}

#[test]
fn a_mitre_at_an_angle_and_a_turned_profile() {
    let Some((mut session, dir, part)) = open("angle") else {
        return;
    };
    // 60 degrees between the two lines.
    let lines = [
        [[0.0, 0.0], [200.0, 0.0]],
        [[0.0, 0.0], [100.0, 100.0 * 3.0_f64.sqrt()]],
    ];
    let path = sketch(&mut session, &part, &lines);
    let definition = json!({"size": "CHS 48.3x3.2", "rotation": "30 deg"});
    let got = members(&mut session, &part, definition, &path);
    let area = PI * (48.3 - 3.2) * 3.2;
    close(&got, &[200.0 * area, 200.0 * area]);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn an_angle_section_keeps_its_area_along_a_lone_line() {
    let Some((mut session, dir, part)) = open("lone") else {
        return;
    };
    let path = sketch(&mut session, &part, &[[[0.0, 0.0], [0.0, 250.0]]]);
    let got = members(&mut session, &part, json!({"size": "L 40x40x4"}), &path);
    // Legs, plus the root fillet, less the two toe roundings.
    let area = 4.0 * 76.0 + (1.0 - PI / 4.0) * (36.0 - 2.0 * 9.0);
    close(&got, &[250.0 * area]);
    let _ = std::fs::remove_dir_all(dir);
}

/// The volume of each body of a part that built cleanly.
fn volumes(session: &mut Session) -> Vec<f64> {
    let state = session.rebuild()["parts"][0].clone();
    assert_eq!(state["clean"], true, "{state}");
    state["bodies"]
        .as_array()
        .unwrap()
        .iter()
        .map(|b| {
            assert_eq!(b["valid"], true, "{b}");
            b["volume"].as_f64().unwrap()
        })
        .collect()
}

fn add(session: &mut Session, part: &Value, kind: &str, definition: Value) -> Value {
    run(
        session,
        "feature.create",
        json!({"part": part, "type": kind, "definition": definition}),
    )["id"]
        .clone()
}

/// A T joint: a horizontal tube and one standing on its middle, which starts inside it (or
/// short of it).
fn tee(session: &mut Session, part: &Value, foot: f64) -> String {
    let lines = [[[0.0, 0.0], [400.0, 0.0]], [[200.0, foot], [200.0, 300.0]]];
    let path = sketch(session, part, &lines);
    let made = add(
        session,
        part,
        "builtin/structural_member",
        json!({"path": {"sketch": path}, "size": "SHS 40x40x3"}),
    );
    made.as_str().unwrap().to_owned()
}

#[test]
fn trim_extends_and_shortens_an_end_to_a_face() {
    for foot in [0.0, 90.0] {
        let Some((mut session, dir, part)) = open(&format!("trim{foot}")) else {
            return;
        };
        let member = tee(&mut session, &part, foot);
        // The profile's sides run x0, x1, ... from its lower left corner: x3 looks to the
        // right of the line, x7 to the left.
        let side = format!("{member}/side/e_a1x3");
        add(
            &mut session,
            &part,
            "builtin/trim_member",
            json!({"ends": [{"face": format!("{member}/side/e_a2xstart")}],
                   "to": [{"face": side}]}),
        );
        // The second member now stands on the face at y = 20.
        close(&volumes(&mut session), &[400.0 * shs(), 280.0 * shs()]);
        let _ = std::fs::remove_dir_all(dir);
    }
}

#[test]
fn an_end_cap_closes_a_tube_with_its_outline() {
    let Some((mut session, dir, _)) = open("cap") else {
        return;
    };
    for (size, outline) in [
        ("SHS 40x40x3", 1600.0 - (4.0 - PI) * 36.0),
        ("CHS 48.3x3.2", PI * 48.3 * 48.3 / 4.0),
    ] {
        let part = run(&mut session, "part.create", json!({"name": size}))["id"].clone();
        let path = sketch(&mut session, &part, &[[[0.0, 0.0], [200.0, 0.0]]]);
        let member = add(
            &mut session,
            &part,
            "builtin/structural_member",
            json!({"path": {"sketch": path}, "size": size}),
        );
        let face = format!("{}/side/e_a1xend", member.as_str().unwrap());
        add(
            &mut session,
            &part,
            "builtin/end_cap",
            json!({"faces": [{"face": face}], "thickness": "3 mm"}),
        );
        let state = session.rebuild();
        let made = state["parts"]
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["id"] == part)
            .unwrap();
        assert_eq!(made["clean"], true, "{made}");
        let cap = made["bodies"][1]["volume"].as_f64().unwrap();
        assert!((cap / (3.0 * outline) - 1.0).abs() < 1e-6, "{size}: {cap}");
    }
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_gusset_is_a_triangle_in_the_corner() {
    let Some((mut session, dir, part)) = open("gusset") else {
        return;
    };
    let member = tee(&mut session, &part, 20.0);
    let top = format!("{member}/side/e_a1x3");
    let upright = format!("{member}/side/e_a2x7");
    add(
        &mut session,
        &part,
        "builtin/gusset",
        json!({"first": [{"face": top}], "second": [{"face": upright}],
               "distance": "40 mm", "distance2": "30 mm", "thickness": "5 mm"}),
    );
    let got = volumes(&mut session);
    assert_eq!(got.len(), 3, "{got:?}");
    assert!((got[2] - 40.0 * 30.0 / 2.0 * 5.0).abs() < 1e-6, "{got:?}");
    let _ = std::fs::remove_dir_all(dir);
}

/// A side face is not an end: Trim/Extend would push a wall out into a slab and End Cap
/// would build a plate on the side of the tube (issue 701).
#[test]
fn a_side_face_is_not_taken_for_an_end() {
    let Some((mut session, dir, part)) = open("side") else {
        return;
    };
    let member = tee(&mut session, &part, 0.0);
    for (kind, definition) in [
        (
            "builtin/trim_member",
            json!({"ends": [{"face": format!("{member}/side/e_a2x3")}],
                   "to": [{"face": format!("{member}/side/e_a1x3")}]}),
        ),
        (
            "builtin/end_cap",
            json!({"faces": [{"face": format!("{member}/side/e_a1x3")}], "thickness": "3 mm"}),
        ),
    ] {
        add(&mut session, &part, kind, definition);
        let state = session.rebuild()["parts"][0].clone();
        assert_eq!(state["clean"], false, "{kind}: {state}");
        assert!(
            state.to_string().contains("pick the end face of a member"),
            "{state}"
        );
        session.undo().unwrap();
    }
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_weld_bead_records_edges_and_adds_nothing() {
    let Some((mut session, dir, part)) = open("bead") else {
        return;
    };
    let path = sketch(&mut session, &part, &FRAME);
    let before = members(&mut session, &part, json!({"size": "SHS 40x40x3"}), &path);
    let features = session
        .bus()
        .working()
        .project
        .parts()
        .next()
        .unwrap()
        .features
        .clone();
    let member = features.last().unwrap().id.to_string();
    let edge = |side: &str| {
        json!({"edge": {"between": [format!("{member}/side/e_a1{side}"),
                                    format!("{member}/side/e_a1xstart")]}})
    };
    let params = json!({"part": part, "type": "builtin/weld_bead",
                        "definition": {"edges": [edge("x0"), edge("x2")], "weld_size": "4 mm"}});
    let bead = run(&mut session, "feature.create", params)["id"].clone();
    let state = session.rebuild()["parts"][0].clone();
    assert_eq!(state["clean"], true, "{state}");
    let after: Vec<f64> = state["bodies"]
        .as_array()
        .unwrap()
        .iter()
        .map(|b| b["volume"].as_f64().unwrap())
        .collect();
    close(&after, &before);

    // Both edges are marked, whichever way round their faces were written.
    let marked = collet_app_core::weld_bead_edges(&session.working_snapshot());
    let shown = session.display();
    let found = shown
        .bodies
        .iter()
        .flat_map(|b| &b.edges)
        .filter(|e| marked.iter().any(|m| e.is_referred_to_by(m)))
        .count();
    assert_eq!(found, 2, "{marked:?}");

    // A size that is not a weld is refused at the feature.
    let params = json!({"part": part, "id": bead,
                        "definition": {"edges": [edge("x0")], "weld_size": "0 mm"}});
    run(&mut session, "feature.edit", params);
    let state = session.rebuild()["parts"][0].clone();
    assert_eq!(state["clean"], false, "{state}");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn new_weldment_features_are_named_as_in_solidworks() {
    let Some((mut session, dir, part)) = open("names") else {
        return;
    };
    let path = sketch(&mut session, &part, &FRAME);
    let face = json!([{"face": "f_a/cap-end"}]);
    for (kind, definition) in [
        ("structural_member", json!({"path": {"sketch": path}})),
        ("trim_member", json!({"ends": face, "to": face})),
        ("end_cap", json!({"faces": face, "thickness": "3 mm"})),
    ] {
        add(&mut session, &part, &format!("builtin/{kind}"), definition);
    }
    let names: Vec<String> = session
        .bus()
        .working()
        .project
        .parts()
        .next()
        .unwrap()
        .features
        .iter()
        .skip(1)
        .map(|f| f.name.clone())
        .collect();
    assert_eq!(names, ["Structural Member1", "Trim/Extend1", "End Cap1"]);
    let _ = std::fs::remove_dir_all(dir);
}
