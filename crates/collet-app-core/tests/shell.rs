//! `builtin/shell` through a real session, against closed forms (R9-4). Needs OpenCASCADE;
//! skipped without it unless `COLLET_REQUIRE_KERNELS` names `occt`.
#![allow(clippy::unwrap_used)]

use std::f64::consts::PI;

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
        let dir = std::env::temp_dir().join(format!("collet-shell-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut session = Session::create(&dir, "Shell").unwrap();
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
            .run(Actor::Cli, "part.create", json!({"name": "Shelled"}))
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

    fn box_part(&mut self, w: f64, d: f64, h: f64) -> String {
        let corners = [[0.0, 0.0], [w, 0.0], [w, d], [0.0, d]];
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
            json!({"profile": {"sketch": sk}, "depth": format!("{h} mm")}),
        )
        .as_str()
        .unwrap()
        .to_owned()
    }

    fn cylinder_part(&mut self, radius: f64, h: f64) -> String {
        let sk = self.create(
            "builtin/sketch",
            json!({
                "plane": {"datum": "XY"},
                "entities": [
                    {"id": "e_c1", "circle": {"center": [0.0, 0.0], "radius": radius}}
                ]
            }),
        );
        self.create(
            "builtin/extrude",
            json!({"profile": {"sketch": sk}, "depth": format!("{h} mm")}),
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

#[test]
fn box_shelled_with_top_open() {
    let Some(mut model) = Model::new("box-open") else {
        return;
    };
    let extrude = model.box_part(40.0, 30.0, 20.0);
    model.create(
        "builtin/shell",
        json!({
            "faces": [{"face": format!("{extrude}/cap-end")}],
            "thickness": "2 mm"
        }),
    );
    let body = model.one_body();
    let expected = 40.0 * 30.0 * 20.0 - 36.0 * 26.0 * 18.0;
    near(body["volume"].as_f64().unwrap(), expected);
    assert_eq!(body["faces"].as_u64(), Some(11), "{body}");
}

#[test]
fn cylinder_shelled_with_top_open_has_2mm_wall() {
    let Some(mut model) = Model::new("cyl-open") else {
        return;
    };
    let extrude = model.cylinder_part(15.0, 20.0);
    model.create(
        "builtin/shell",
        json!({
            "faces": [{"face": format!("{extrude}/cap-end")}],
            "thickness": "2 mm"
        }),
    );
    let body = model.one_body();
    let expected = PI * (15.0_f64.powi(2) - 13.0_f64.powi(2)) * 18.0 + PI * 15.0_f64.powi(2) * 2.0;
    near(body["volume"].as_f64().unwrap(), expected);

    // Check the measured wall thickness between the outer cylinder and the inner offset cylinder.
    let display = model.session.display();
    let shown = &display.bodies[0];
    let outer = shown
        .faces
        .iter()
        .find(|f| f.name == format!("{extrude}/side/e_c1"))
        .expect("outer cylindrical face");
    let inner = shown
        .faces
        .iter()
        .find(|f| f.name.contains("/offset/") && f.name.contains("e_c1"))
        .expect("inner offset cylindrical face");
    let (
        Shape::Face {
            surface: Surface::Cylinder { radius: r_out, .. },
            ..
        },
        Shape::Face {
            surface: Surface::Cylinder { radius: r_in, .. },
            ..
        },
    ) = (&outer.shape, &inner.shape)
    else {
        panic!(
            "expected two cylindrical faces, got {:?} and {:?}",
            outer.shape, inner.shape
        );
    };
    near(r_out - r_in, 2.0);
}

#[test]
fn empty_face_list_is_refused_with_clear_message() {
    let Some(mut model) = Model::new("box-empty") else {
        return;
    };
    let _extrude = model.box_part(40.0, 30.0, 20.0);
    let err = model
        .run(
            "feature.create",
            json!({
                "type": "builtin/shell",
                "definition": {
                    "faces": [],
                    "thickness": "2 mm"
                }
            }),
        )
        .expect_err("empty face list should be refused");
    assert!(
        err.contains("pick at least one face to remove"),
        "unexpected error: {err}"
    );
    let body = model.one_body();
    near(body["volume"].as_f64().unwrap(), 40.0 * 30.0 * 20.0);
}

#[test]
fn thickness_larger_than_half_width_reports_error_and_no_invalid_body() {
    let Some(mut model) = Model::new("too-thick") else {
        return;
    };
    let extrude = model.box_part(40.0, 30.0, 20.0);
    model.create(
        "builtin/shell",
        json!({
            "faces": [{"face": format!("{extrude}/cap-end")}],
            "thickness": "16 mm"
        }),
    );
    let report = model.report();
    let shell = &report["features"][2];
    assert_eq!(shell["status"], json!("error"), "{report}");
    let message = shell["message"].as_str().unwrap_or_default();
    assert!(!message.is_empty(), "{report}");
    // The original valid box stays; no invalid body enters the part.
    for body in report["bodies"].as_array().unwrap() {
        assert_eq!(body["valid"], json!(true), "{report}");
    }
}
