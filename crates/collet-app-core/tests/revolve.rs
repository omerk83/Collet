//! `builtin/revolve` through a real session, against closed forms. Needs a kernel that can
//! revolve (OpenCASCADE); skipped without one unless `COLLET_REQUIRE_KERNELS` names it.
#![allow(clippy::unwrap_used)]

use std::f64::consts::PI;

use collet_app_core::{KernelChoice, Session};
use collet_commands::Actor;
use serde_json::{Value, json};

struct Model {
    session: Session,
    part: Value,
}

impl Model {
    fn new(name: &str) -> Option<Model> {
        let dir =
            std::env::temp_dir().join(format!("collet-revolve-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut session = Session::create(&dir, "Revolve").unwrap();
        if session.use_kernel(KernelChoice::Occt).is_err() {
            let required = std::env::var("COLLET_REQUIRE_KERNELS").unwrap_or_default();
            assert!(
                !required.split(',').any(|k| k.trim() == "occt"),
                "COLLET_REQUIRE_KERNELS names occt, but this build does not have it"
            );
            eprintln!("skipped: this build has no OpenCASCADE kernel (see docs/building.md)");
            return None;
        }
        let part = session
            .run(Actor::Cli, "part.create", json!({"name": "Turned"}))
            .unwrap()["id"]
            .clone();
        Some(Model { session, part })
    }

    fn run(&mut self, command: &str, mut params: Value) -> Result<Value, String> {
        params["part"] = self.part.clone();
        self.session
            .run(Actor::Cli, command, params)
            .map_err(|e| e.to_string())
    }

    fn create(&mut self, kind: &str, definition: Value) -> Value {
        self.run(
            "feature.create",
            json!({"type": kind, "definition": definition}),
        )
        .unwrap_or_else(|e| panic!("{kind}: {e}"))["id"]
            .clone()
    }

    fn sketch(&mut self, entities: Value) -> Value {
        self.create(
            "builtin/sketch",
            json!({"plane": {"datum": "XY"}, "entities": entities}),
        )
    }

    fn report(&mut self) -> Value {
        self.session.rebuild()["parts"][0].clone()
    }

    /// The one body: volume, surfaces, validity. Panics with the report if not exactly one.
    fn body(&mut self) -> Value {
        let report = self.report();
        let bodies = report["bodies"].as_array().unwrap();
        assert_eq!(bodies.len(), 1, "{report:#}");
        assert_eq!(bodies[0]["valid"], json!(true), "{report:#}");
        bodies[0].clone()
    }
}

fn polygon(prefix: &str, points: &[[f64; 2]]) -> Vec<Value> {
    (0..points.len())
        .map(|i| {
            json!({"id": format!("e_{prefix}{}", i + 1),
                   "line": {"from": points[i], "to": points[(i + 1) % points.len()]}})
        })
        .collect()
}

fn close(actual: &Value, expected: f64) {
    let actual = actual.as_f64().unwrap();
    assert!(
        (actual - expected).abs() <= 1e-9 * expected.abs().max(1.0),
        "{actual} is not {expected}"
    );
}

#[test]
fn a_rectangle_turned_about_its_own_edge_is_a_cylinder() {
    let Some(mut m) = Model::new("edge") else {
        return;
    };
    // Its left side, x = 0 from (0, 10) down to (0, 0), is the axis.
    let sketch = m.sketch(json!(polygon(
        "r",
        &[[0.0, 0.0], [4.0, 0.0], [4.0, 10.0], [0.0, 10.0]]
    )));
    m.create(
        "builtin/revolve",
        json!({"profile": {"sketch": sketch}, "axis": {"line": "e_r4"}, "angle": "360 deg"}),
    );
    let body = m.body();
    close(&body["volume"], PI * 16.0 * 10.0);
    assert_eq!(body["surfaces"], json!({"cylinder": 1, "plane": 2}));
}

#[test]
fn pappus_about_a_distant_centerline_and_a_partial_turn() {
    let Some(mut m) = Model::new("pappus") else {
        return;
    };
    let mut entities = polygon("r", &[[20.0, 0.0], [26.0, 0.0], [26.0, 8.0], [20.0, 8.0]]);
    entities.push(
        json!({"id": "e_c1", "line": {"from": [0, 0], "to": [0, 10]},
                         "construction": true}),
    );
    let sketch = m.sketch(json!(entities));
    let revolve = m.create(
        "builtin/revolve",
        json!({"profile": {"sketch": sketch}, "axis": {"line": "e_c1"}, "angle": "turn"}),
    );
    // Area 48, centroid 23 from the axis.
    m.run("parameter.set", json!({"name": "turn", "expr": "360 deg"}))
        .unwrap();
    let body = m.body();
    close(&body["volume"], 48.0 * 2.0 * PI * 23.0);
    assert_eq!(body["surfaces"], json!({"cylinder": 2, "plane": 2}));
    // A quarter turn, each way and half each way: the same volume, two caps more.
    m.run("parameter.set", json!({"name": "turn", "expr": "90 deg"}))
        .unwrap();
    for direction in ["forward", "reverse", "symmetric"] {
        m.run(
            "feature.edit",
            json!({"id": revolve, "definition": {
                "profile": {"sketch": sketch}, "axis": {"line": "e_c1"}, "angle": "turn",
                "direction": direction}}),
        )
        .unwrap();
        let body = m.body();
        close(&body["volume"], 48.0 * PI / 2.0 * 23.0);
        assert_eq!(
            body["surfaces"],
            json!({"cylinder": 2, "plane": 4}),
            "{direction}"
        );
    }
}

#[test]
fn a_triangle_makes_a_cone_and_a_circle_a_torus() {
    let Some(mut m) = Model::new("cone") else {
        return;
    };
    let mut entities = polygon("t", &[[0.0, 0.0], [5.0, 0.0], [0.0, 12.0]]);
    entities.push(json!({"id": "e_o1", "circle": {"center": [30, 6], "radius": 3}}));
    let sketch = m.sketch(json!(entities));
    // The triangle's side on the axis (from (0, 12) down to (0, 0)) is the axis; both
    // regions turn about it.
    m.create(
        "builtin/revolve",
        json!({"profile": {"sketch": sketch}, "axis": {"line": "e_t3"}, "angle": "360 deg"}),
    );
    let report = m.report();
    let bodies = report["bodies"].as_array().unwrap();
    assert_eq!(bodies.len(), 2, "{report:#}");
    let mut found: Vec<(Value, f64)> = bodies
        .iter()
        .map(|b| (b["surfaces"].clone(), b["volume"].as_f64().unwrap()))
        .collect();
    found.sort_by(|a, b| a.1.total_cmp(&b.1));
    assert_eq!(found[0].0, json!({"cone": 1, "plane": 1}));
    close(&json!(found[0].1), PI * 25.0 * 12.0 / 3.0);
    assert_eq!(found[1].0, json!({"torus": 1}));
    close(&json!(found[1].1), PI * 9.0 * 2.0 * PI * 30.0);
}

#[test]
fn a_revolved_cut_removes_a_groove() {
    let Some(mut m) = Model::new("cut") else {
        return;
    };
    // A shaft: radius 10, 40 long, about the Y axis.
    let mut entities = polygon("s", &[[0.0, 0.0], [10.0, 0.0], [10.0, 40.0], [0.0, 40.0]]);
    let shaft = m.sketch(json!(entities.clone()));
    m.create(
        "builtin/revolve",
        json!({"profile": {"sketch": shaft}, "axis": {"line": "e_s4"}, "angle": "360 deg"}),
    );
    // A 4 x 4 rectangle from radius 8 to 12, turned about the same axis and cut: a groove
    // 2 deep and 4 wide.
    entities = polygon("g", &[[8.0, 10.0], [12.0, 10.0], [12.0, 14.0], [8.0, 14.0]]);
    entities.push(
        json!({"id": "e_c1", "line": {"from": [0, 0], "to": [0, 40]},
                         "construction": true}),
    );
    let groove = m.sketch(json!(entities));
    m.create(
        "builtin/revolve",
        json!({"profile": {"sketch": groove}, "axis": {"line": "e_c1"}, "angle": "360 deg",
               "operation": "cut"}),
    );
    let body = m.body();
    close(
        &body["volume"],
        PI * 100.0 * 40.0 - PI * (100.0 - 64.0) * 4.0,
    );
    // The outer cylinder in two pieces, the groove's floor, its two walls and the ends.
    assert_eq!(body["surfaces"], json!({"cylinder": 3, "plane": 4}));
}

#[test]
fn bad_inputs_are_reported_on_the_feature() {
    let Some(mut m) = Model::new("bad") else {
        return;
    };
    let mut entities = polygon("r", &[[0.0, 0.0], [10.0, 0.0], [10.0, 4.0], [0.0, 4.0]]);
    entities.push(
        json!({"id": "e_x1", "line": {"from": [5, -5], "to": [5, 10]},
                         "construction": true}),
    );
    entities.push(
        json!({"id": "e_o1", "circle": {"center": [50, 50], "radius": 1},
                         "construction": true}),
    );
    let sketch = m.sketch(json!(entities));
    let attempts = [
        (json!({"line": "e_x1"}), "360 deg", "crosses"),
        (json!({"line": "e_o1"}), "360 deg", "not a line"),
        (json!({"line": "e_zz"}), "360 deg", "no entity"),
        (json!({"line": "e_r4"}), "0 deg", "more than 0"),
        (json!({"line": "e_r4"}), "400 deg", "at most 360"),
    ];
    for (axis, angle, words) in attempts {
        m.run("feature.delete", json!({"id": "f_none"})).ok();
        let id = m.create(
            "builtin/revolve",
            json!({"profile": {"sketch": sketch}, "axis": axis, "angle": angle}),
        );
        let report = m.report();
        let feature = report["features"]
            .as_array()
            .unwrap()
            .iter()
            .find(|f| f["id"] == id)
            .unwrap()
            .clone();
        assert_eq!(feature["status"], json!("error"), "{feature:#}");
        let message = feature["message"].as_str().unwrap();
        assert!(message.contains(words), "{words}: {message}");
        m.run("feature.delete", json!({"id": id})).unwrap();
    }
    // A definition that cannot be read is refused by the command.
    let refused = m.run(
        "feature.create",
        json!({"type": "builtin/revolve",
               "definition": {"profile": {"sketch": sketch}, "axis": "e_r4", "angle": "1 deg"}}),
    );
    assert!(refused.unwrap_err().contains("axis"));
}
