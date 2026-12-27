//! A flat pattern view on a drawing, its bend notes and its bend table. Needs OpenCASCADE;
//! skipped without it.
#![allow(clippy::unwrap_used)]

use collet_app_core::{KernelChoice, Session};
use collet_commands::Actor;
use serde_json::{Value, json};

fn run(session: &mut Session, command: &str, params: Value) -> Value {
    session
        .run(Actor::Cli, command, params)
        .unwrap_or_else(|e| panic!("{command}: {e}"))
}

/// The cross-section of an L: a flat 20 long, 2 thick, and a flange 15 above its bend of
/// inside radius 3; extruded 30.
fn bracket(session: &mut Session, part: &Value) {
    let line = |i: u32, from: [f64; 2], to: [f64; 2]| json!({"id": format!("e_b{i}"), "line": {"from": from, "to": to}});
    let arc = |i: u32, from: [f64; 2], to: [f64; 2]| {
        json!({"id": format!("e_b{i}"),
               "arc": {"center": [20.0, 5.0], "from": from, "to": to}})
    };
    let entities = [
        arc(1, [20.0, 0.0], [25.0, 5.0]),
        line(2, [25.0, 5.0], [25.0, 20.0]),
        line(3, [25.0, 20.0], [23.0, 20.0]),
        line(4, [23.0, 20.0], [23.0, 5.0]),
        arc(5, [20.0, 2.0], [23.0, 5.0]),
        line(6, [20.0, 2.0], [0.0, 2.0]),
        line(7, [0.0, 2.0], [0.0, 0.0]),
        line(8, [0.0, 0.0], [20.0, 0.0]),
    ];
    let sketch = run(
        session,
        "feature.create",
        json!({"part": part, "type": "builtin/sketch",
               "definition": {"plane": {"datum": "XY"}, "entities": entities}}),
    )["id"]
        .clone();
    run(
        session,
        "feature.create",
        json!({"part": part, "type": "builtin/extrude",
               "definition": {"profile": {"sketch": sketch}, "depth": "w",
                              "operation": "new"}}),
    );
    // A hole of 6 through the flat, 10 from its free end and 15 from a side.
    let circle = json!([{"id": "e_h1", "circle": {"center": [10.0, 15.0], "radius": 3.0}}]);
    let sketch = run(
        session,
        "feature.create",
        json!({"part": part, "type": "builtin/sketch",
               "definition": {"plane": {"datum": "XZ"}, "entities": circle}}),
    )["id"]
        .clone();
    run(
        session,
        "feature.create",
        json!({"part": part, "type": "builtin/extrude",
               "definition": {"profile": {"sketch": sketch}, "end": "through_all",
                              "direction": "reverse", "operation": "cut"}}),
    );
}

fn texts(exported: &str) -> Vec<&str> {
    // A DXF text is group code 1 and the next line.
    let lines: Vec<&str> = exported.lines().map(str::trim).collect();
    lines
        .windows(2)
        .filter(|w| w[0] == "1")
        .map(|w| w[1])
        .collect()
}

#[test]
fn a_flat_view_has_bend_notes_and_a_bend_table_takes_them_over() {
    let dir = std::env::temp_dir().join(format!("collet-flat-drawing-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let mut s = Session::create(&dir, "Sheet").unwrap();
    if s.use_kernel(KernelChoice::Occt).is_err() {
        let required = std::env::var("COLLET_REQUIRE_KERNELS").unwrap_or_default();
        assert!(!required.split(',').any(|k| k.trim() == "occt"));
        eprintln!("skipped: this build has no OpenCASCADE kernel");
        return;
    }
    let part = run(&mut s, "part.create", json!({"name": "Sheet"}))["id"].clone();
    run(
        &mut s,
        "parameter.set",
        json!({"part": part, "name": "w", "expr": "30 mm"}),
    );
    bracket(&mut s, &part);
    let made = run(
        &mut s,
        "drawing.create",
        json!({"name": "D", "model": {"document": part}, "paper": "asme-b"}),
    );
    let (drawing, sheet) = (made["id"].clone(), made["sheet"].clone());
    let view = run(
        &mut s,
        "view.add",
        json!({"drawing": drawing, "sheet": sheet, "position": [150, 140],
               "kind": {"kind": "flat_pattern", "k_factor": 0.44}}),
    )["id"]
        .clone();
    let export = |s: &mut Session| {
        let result = run(
            s,
            "drawing.export",
            json!({"drawing": drawing, "path": "flat.dxf"}),
        );
        assert_eq!(result["warnings"], json!([]), "{result}");
        std::fs::read_to_string(dir.join("flat.dxf")).unwrap()
    };
    let out = export(&mut s);
    let found = texts(&out);
    assert!(found.contains(&"UP 90%%d R 3"), "{found:?}");
    assert!(found.contains(&"FLAT PATTERN"), "{found:?}");

    let projected = s.run(
        Actor::Cli,
        "view.add",
        json!({"drawing": drawing, "sheet": sheet, "position": [150, 40],
               "kind": {"kind": "projected", "from": view, "direction": "down"}}),
    );
    assert!(projected.unwrap_err().to_string().contains("flat pattern"));

    run(
        &mut s,
        "table.add",
        json!({"drawing": drawing, "sheet": sheet, "kind": "bend", "view": view,
               "position": [300, 250]}),
    );
    let read = run(&mut s, "table.list", json!({"drawing": drawing}));
    assert_eq!(
        read["tables"][0]["rows"],
        json!([["A", "UP", "90°", "3"]]),
        "{read}"
    );
    let out = export(&mut s);
    let found = texts(&out);
    assert!(!found.contains(&"UP 90%%d R 3"), "{found:?}");
    assert!(found.contains(&"INNER RADIUS"), "{found:?}");

    // Seen from the other side the bend goes down.
    run(
        &mut s,
        "view.set",
        json!({"drawing": drawing, "view": view, "flip": true}),
    );
    let read = run(&mut s, "table.list", json!({"drawing": drawing}));
    assert_eq!(read["tables"][0]["rows"][0][1], "DOWN", "{read}");
    let _ = std::fs::remove_dir_all(dir);
}

/// The targets of a view that are lines standing upright (`axis` 0) or level (1), from the
/// lowest up, with the bend line's axis or without it.
fn lines(targets: &[Value], axis: usize, bend: bool) -> Vec<&Value> {
    let at = |t: &Value, end: usize| t["points"][end][axis].as_f64().unwrap();
    let mut found: Vec<&Value> = targets
        .iter()
        .filter(|t| t["shape"] == "line" && (at(t, 0) - at(t, 1)).abs() < 1e-6)
        .filter(|t| {
            let anchor = t["anchor"]["anchor"].as_str().unwrap();
            anchor.starts_with("axis ") == bend
        })
        .collect();
    found.sort_by(|a, b| at(a, 0).total_cmp(&at(b, 0)));
    found
}

#[test]
fn dimensions_on_a_flat_view_give_the_blank_and_follow_the_model() {
    let dir = std::env::temp_dir().join(format!("collet-flat-dims-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let mut s = Session::create(&dir, "Sheet").unwrap();
    if s.use_kernel(KernelChoice::Occt).is_err() {
        let required = std::env::var("COLLET_REQUIRE_KERNELS").unwrap_or_default();
        assert!(!required.split(',').any(|k| k.trim() == "occt"));
        eprintln!("skipped: this build has no OpenCASCADE kernel");
        return;
    }
    let part = run(&mut s, "part.create", json!({"name": "Sheet"}))["id"].clone();
    run(
        &mut s,
        "parameter.set",
        json!({"part": part, "name": "w", "expr": "30 mm"}),
    );
    bracket(&mut s, &part);
    let made = run(
        &mut s,
        "drawing.create",
        json!({"name": "D", "model": {"document": part}, "paper": "asme-b"}),
    );
    let (drawing, sheet) = (made["id"].clone(), made["sheet"].clone());
    let view = run(
        &mut s,
        "view.add",
        json!({"drawing": drawing, "sheet": sheet, "position": [150, 140],
               "kind": {"kind": "flat_pattern", "k_factor": 0.44}}),
    )["id"]
        .clone();
    let found = run(
        &mut s,
        "dimension.anchors",
        json!({"drawing": drawing, "view": view}),
    );
    let targets = found["anchors"].as_array().unwrap().clone();
    let upright = lines(&targets, 0, false);
    let level = lines(&targets, 1, false);
    let bend = lines(&targets, 0, true);
    let hole = targets
        .iter()
        .find(|t| t["shape"] == "circle")
        .expect("the hole");
    assert_eq!(bend.len(), 1, "{found}");
    let (left, right) = (upright[0], upright[upright.len() - 1]);
    let (low, high) = (level[0], level[level.len() - 1]);
    let allowance = std::f64::consts::FRAC_PI_2 * (3.0 + 0.44 * 2.0);
    let length = 20.0 + 15.0 + allowance;
    // Which end of the blank the hole is near goes by the side it is seen from.
    let at = |t: &Value| t["points"][0][0].as_f64().unwrap();
    let near = if at(hole) - at(left) < at(right) - at(hole) {
        left
    } else {
        right
    };
    let wanted = [
        ("horizontal", left, right, length),
        ("vertical", low, high, 30.0),
        ("horizontal", near, hole, 10.0),
        ("vertical", low, hole, 15.0),
        ("horizontal", hole, bend[0], 10.0 + allowance / 2.0),
    ];
    for (kind, a, b, _) in wanted {
        run(
            &mut s,
            "dimension.add",
            json!({"drawing": drawing, "view": view, "kind": kind,
                   "anchors": [a["anchor"], b["anchor"]]}),
        );
    }
    let values = |s: &mut Session| -> Vec<f64> {
        let all = run(s, "dimension.list", json!({"drawing": drawing}));
        all["dimensions"]
            .as_array()
            .unwrap()
            .iter()
            .map(|d| {
                assert_eq!(d["status"], "shown", "{d}");
                d["value"].as_f64().unwrap()
            })
            .collect()
    };
    for (value, (.., expected)) in values(&mut s).iter().zip(wanted) {
        assert!((value - expected).abs() < 1e-6, "{value} is not {expected}");
    }
    run(
        &mut s,
        "parameter.set",
        json!({"part": part, "name": "w", "expr": "40 mm"}),
    );
    let after = values(&mut s);
    assert!((after[1] - 40.0).abs() < 1e-6, "{after:?}");
    // The hole stayed where the sketch has it.
    assert!((after[3] - 15.0).abs() < 1e-6, "{after:?}");
    let _ = std::fs::remove_dir_all(dir);
}
