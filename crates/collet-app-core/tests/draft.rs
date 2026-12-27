//! `builtin/draft` through a real session, against closed forms (R9-6). Needs OpenCASCADE;
//! skipped without it unless `COLLET_REQUIRE_KERNELS` names `occt`.
#![allow(clippy::unwrap_used)]

use collet_app_core::measure::Shape;
use collet_app_core::{KernelChoice, Session};
use collet_commands::Actor;
use collet_kernel_api::Surface;
use serde_json::{Value, json};

struct Model {
    session: Session,
    part: Value,
}

impl Model {
    fn new(name: &str) -> Option<Model> {
        let dir = std::env::temp_dir().join(format!("collet-draft-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut session = Session::create(&dir, "Draft").unwrap();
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
            .run(Actor::Cli, "part.create", json!({"name": "Drafted"}))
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

    fn box_at(&mut self, x0: f64, y0: f64, w: f64, d: f64, h: f64, op: &str) -> String {
        let corners = [[x0, y0], [x0 + w, y0], [x0 + w, y0 + d], [x0, y0 + d]];
        let lines: Vec<Value> = (0..4)
            .map(|i| {
                json!({"id": format!("e_b{}", i + 1),
                       "line": {"from": corners[i], "to": corners[(i + 1) % 4]}})
            })
            .collect();
        let sk = self.create(
            "builtin/sketch",
            json!({"plane": {"datum": "XY"}, "entities": lines}),
        );
        self.create(
            "builtin/extrude",
            json!({"profile": {"sketch": sk}, "depth": format!("{h} mm"), "operation": op}),
        )
        .as_str()
        .unwrap()
        .to_owned()
    }

    fn report(&mut self) -> Value {
        self.session.rebuild()["parts"][0].clone()
    }

    fn one_body(&mut self) -> Value {
        let report = self.report();
        let bodies = report["bodies"].as_array().unwrap();
        assert_eq!(bodies.len(), 1, "{report}");
        let body = &bodies[0];
        assert_eq!(body["valid"], json!(true), "{report}");
        body.clone()
    }
}

fn near(got: f64, want: f64) {
    let err = (got - want).abs();
    assert!(
        err <= 1e-6 * want.abs().max(1.0),
        "got {got}, expected {want} (diff {err})"
    );
}

/// Exact volume of a rectangular frustum with base `a × b`, top `a2 × b2`, and height `h`.
fn frustum_volume(a: f64, b: f64, a2: f64, b2: f64, h: f64) -> f64 {
    h / 6.0 * (a * b + a2 * b2 + (a + a2) * (b + b2))
}

fn side_faces(extrude: &str) -> Vec<Value> {
    (1..=4)
        .map(|i| json!({"face": format!("{extrude}/side/e_b{i}")}))
        .collect()
}

#[test]
fn block_sides_drafted_5_deg_matches_frustum_and_measured_angle() {
    let Some(mut model) = Model::new("block-5deg") else {
        return;
    };
    let (w, d, h) = (40.0, 30.0, 20.0);
    let extrude = model.box_at(0.0, 0.0, w, d, h, "new");
    model.create(
        "builtin/draft",
        json!({
            "neutral": [{"face": format!("{extrude}/cap-start")}],
            "faces": side_faces(&extrude),
            "angle": "5 deg"
        }),
    );
    let body = model.one_body();
    let delta = 2.0 * h * 5.0_f64.to_radians().tan();
    let expected = frustum_volume(w, d, w - delta, d - delta, h);
    near(body["volume"].as_f64().unwrap(), expected);

    // Each drafted side face normal makes an angle of 5 deg with the XY plane (i.e. |dot(n, +Z)| = sin(5 deg)).
    let display = model.session.display();
    let shown = &display.bodies[0];
    for i in 1..=4 {
        let name = format!("{extrude}/side/e_b{i}");
        let face = shown
            .faces
            .iter()
            .find(|f| f.name == name)
            .unwrap_or_else(|| panic!("missing drafted face {name}"));
        let Shape::Face {
            surface: Surface::Plane { normal, .. },
            ..
        } = face.shape
        else {
            panic!("expected planar drafted face {name}, got {:?}", face.shape);
        };
        let deg = normal[2].abs().asin().to_degrees();
        assert!(
            (deg - 5.0).abs() <= 0.01,
            "face {name}: measured draft angle {deg} deg, expected 5.00 ± 0.01 deg"
        );
    }
}

#[test]
fn flip_gives_larger_top_frustum() {
    let Some(mut model) = Model::new("block-flip") else {
        return;
    };
    let (w, d, h) = (40.0, 30.0, 20.0);
    let extrude = model.box_at(0.0, 0.0, w, d, h, "new");
    model.create(
        "builtin/draft",
        json!({
            "neutral": [{"face": format!("{extrude}/cap-start")}],
            "faces": side_faces(&extrude),
            "angle": "5 deg",
            "flip": "yes"
        }),
    );
    let body = model.one_body();
    let delta = 2.0 * h * 5.0_f64.to_radians().tan();
    let expected = frustum_volume(w, d, w + delta, d + delta, h);
    near(body["volume"].as_f64().unwrap(), expected);
}

#[test]
fn zero_and_ninety_degree_angles_are_refused_with_no_invalid_body() {
    for (tag, angle) in [("zero", "0 deg"), ("ninety", "90 deg")] {
        let Some(mut model) = Model::new(&format!("bad-angle-{tag}")) else {
            return;
        };
        let extrude = model.box_at(0.0, 0.0, 40.0, 30.0, 20.0, "new");
        model.create(
            "builtin/draft",
            json!({
                "neutral": [{"face": format!("{extrude}/cap-start")}],
                "faces": side_faces(&extrude),
                "angle": angle
            }),
        );
        let report = model.report();
        let draft = &report["features"][2];
        assert_eq!(draft["status"], json!("error"), "{report}");
        let msg = draft["message"].as_str().unwrap_or_default();
        assert!(
            msg.contains("0 deg") && msg.contains("90 deg"),
            "unexpected error for {angle}: {msg}"
        );
        for body in report["bodies"].as_array().unwrap() {
            assert_eq!(body["valid"], json!(true), "{report}");
        }
    }
}

#[test]
fn faces_from_two_bodies_are_refused_with_no_invalid_body() {
    let Some(mut model) = Model::new("two-bodies") else {
        return;
    };
    let first = model.box_at(0.0, 0.0, 20.0, 20.0, 20.0, "new");
    let second = model.box_at(40.0, 0.0, 20.0, 20.0, 20.0, "new");
    model.create(
        "builtin/draft",
        json!({
            "neutral": [{"face": format!("{first}/cap-start")}],
            "faces": [
                {"face": format!("{first}/side/e_b1")},
                {"face": format!("{second}/side/e_b1")}
            ],
            "angle": "5 deg"
        }),
    );
    let report = model.report();
    let draft = &report["features"][4];
    assert_eq!(draft["status"], json!("error"), "{report}");
    let msg = draft["message"].as_str().unwrap_or_default();
    assert!(
        msg.contains("one body"),
        "expected one-body refusal, got: {msg}"
    );
    for body in report["bodies"].as_array().unwrap() {
        assert_eq!(body["valid"], json!(true), "{report}");
    }
}
