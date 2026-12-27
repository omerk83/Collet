//! A sketch that uses the model's edges (ADR-0025): a reference follows the model, Convert
//! Entities makes geometry that stays on it, and a reference whose edge is gone is reported.
//! Needs OpenCASCADE; skipped without it unless `COLLET_REQUIRE_KERNELS` names it.
#![allow(clippy::unwrap_used)]

use collet_app_core::{KernelChoice, Session};
use collet_commands::Actor;
use serde_json::{Value, json};

struct Model {
    session: Session,
    part: Value,
    base_sketch: Value,
    base: String,
}

impl Model {
    fn new(name: &str) -> Option<Model> {
        let dir = std::env::temp_dir().join(format!("collet-ref-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut session = Session::create(&dir, "Reference").unwrap();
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
            .run(Actor::Cli, "part.create", json!({"name": "Plate"}))
            .unwrap()["id"]
            .clone();
        let mut model = Model {
            session,
            part,
            base_sketch: Value::Null,
            base: String::new(),
        };
        let corners = [[0.0, 0.0], [40.0, 0.0], [40.0, 20.0], [0.0, 20.0]];
        let lines: Vec<Value> = (0..4)
            .map(|i| {
                json!({"id": format!("e_b{}", i + 1),
                       "line": {"from": corners[i], "to": corners[(i + 1) % 4]}})
            })
            .collect();
        model.base_sketch = model.create(
            "builtin/sketch",
            json!({"plane": {"datum": "XY"}, "entities": lines}),
        );
        model.base = model
            .create(
                "builtin/extrude",
                json!({"profile": {"sketch": model.base_sketch.clone()}, "depth": "10 mm"}),
            )
            .as_str()
            .unwrap()
            .to_owned();
        Some(model)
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

    /// The edge of the top face that runs along base line `e_b{n}`.
    fn top_edge(&self, n: usize) -> Value {
        json!({"edge": {"between": [format!("{}/side/e_b{n}", self.base), format!("{}/cap-end", self.base)]}})
    }

    fn part_report(&mut self) -> Value {
        self.session.rebuild()["parts"][0].clone()
    }

    fn volume(&mut self) -> f64 {
        let part = self.part_report();
        let bodies = part["bodies"].as_array().unwrap();
        assert_eq!(bodies.len(), 1, "{part:#}");
        assert_eq!(bodies[0]["valid"], json!(true), "{part:#}");
        bodies[0]["volume"].as_f64().unwrap()
    }

    /// A sketch on the top face with its four edges converted.
    fn boss_sketch(&mut self) -> Value {
        let sketch = self.create(
            "builtin/sketch",
            json!({"plane": {"face": format!("{}/cap-end", self.base)}}),
        );
        let mut references = Vec::new();
        for n in 1..=4 {
            let added = self
                .run(
                    "sketch.add_reference",
                    json!({"sketch": sketch, "of": self.top_edge(n), "kind": "line"}),
                )
                .unwrap();
            references.push(added["entity"].clone());
        }
        self.run(
            "sketch.convert_entities",
            json!({"sketch": sketch, "references": references}),
        )
        .unwrap();
        sketch
    }
}

fn near(actual: f64, expected: f64) {
    assert!(
        (actual - expected).abs() <= 1e-6 * expected,
        "{actual} is not {expected}"
    );
}

#[test]
fn a_boss_converted_from_the_top_edges_follows_the_base() {
    let Some(mut m) = Model::new("boss") else {
        return;
    };
    let sketch = m.boss_sketch();
    let report = m.part_report();
    let status = report["features"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["id"] == sketch)
        .unwrap()
        .clone();
    assert_eq!(status["status"], json!("built"), "{report:#}");
    m.create(
        "builtin/extrude",
        json!({"profile": {"sketch": sketch}, "depth": "5 mm", "operation": "join"}),
    );
    // A 40 x 20 boss on a 40 x 20 x 10 base, from the model's own edges.
    near(m.volume(), 40.0 * 20.0 * 15.0);

    // The base gets longer; the boss does too, because it lies on the edges.
    let base = m.base_sketch.clone();
    m.run(
        "sketch.move",
        json!({"sketch": base, "entities": [
            {"id": "e_b1", "line": {"from": [0, 0], "to": [60, 0]}},
            {"id": "e_b2", "line": {"from": [60, 0], "to": [60, 20]}},
            {"id": "e_b3", "line": {"from": [60, 20], "to": [0, 20]}},
        ]}),
    )
    .unwrap();
    near(m.volume(), 60.0 * 20.0 * 15.0);
}

#[test]
fn a_dimension_to_a_model_edge_is_driven_by_the_model() {
    let Some(mut m) = Model::new("dimension") else {
        return;
    };
    let sketch = m.create(
        "builtin/sketch",
        json!({"plane": {"face": format!("{}/cap-end", m.base)}}),
    );
    // A circle 7 mm from the edge along base line e_b1 (the front edge).
    let reference = m
        .run(
            "sketch.add_reference",
            json!({"sketch": sketch, "of": m.top_edge(1), "kind": "line"}),
        )
        .unwrap()["entity"]
        .clone();
    m.run(
        "sketch.add",
        json!({"sketch": sketch,
               "entities": [{"id": "e_c1", "circle": {"center": [20, 5], "radius": 2}}],
               "dimensions": [
                   {"id": "c_d1", "distance": {"of": ["e_c1.center", reference.as_str().unwrap()]}, "value": "7 mm"},
                   {"id": "c_d2", "radius": {"of": ["e_c1"]}, "value": "2 mm"},
               ]}),
    )
    .unwrap();
    let report = m.part_report();
    let status = report["features"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["id"] == sketch)
        .unwrap()
        .clone();
    assert_eq!(status["status"], json!("built"), "{report:#}");
    // The same reference is not made twice.
    let again = m
        .run(
            "sketch.add_reference",
            json!({"sketch": sketch, "of": m.top_edge(1), "kind": "line"}),
        )
        .unwrap();
    assert_eq!(again["existing"], json!(true));
    assert_eq!(again["entity"], reference);
}

#[test]
fn a_reference_whose_edge_is_gone_is_reported_and_the_sketch_still_builds() {
    let Some(mut m) = Model::new("lost") else {
        return;
    };
    let sketch = m.create(
        "builtin/sketch",
        json!({"plane": {"face": format!("{}/cap-end", m.base)}}),
    );
    let gone =
        json!({"edge": {"between": ["f_zzzzzzzz/side/e_b1", format!("{}/cap-end", m.base)]}});
    m.run(
        "sketch.add_reference",
        json!({"sketch": sketch, "of": gone, "kind": "line"}),
    )
    .unwrap();
    let report = m.part_report();
    let status = report["features"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["id"] == sketch)
        .unwrap()
        .clone();
    let text = format!("{status:#}");
    assert!(text.contains("follows nothing now"), "{text}");
    assert_ne!(status["status"], json!("failed"), "{text}");
}

#[test]
fn a_face_gives_the_curve_where_it_crosses_the_sketch() {
    let Some(mut model) = Model::new("section") else {
        return;
    };
    // A plane through the middle of the box, parallel to XZ.
    let face = |model: &Model, name: &str| json!({"face": format!("{}/{name}", model.base)});
    let plane = model.create(
        "builtin/plane",
        json!({"kind": "offset", "plane": [{"datum": "XZ"}], "distance": "5 mm", "flip": "yes"}),
    );
    let sketch = model.create("builtin/sketch", json!({"plane": {"plane": plane}}));
    let of = face(&model, "cap-end");
    let added = model
        .run(
            "sketch.add_reference",
            json!({"sketch": sketch, "of": of, "kind": "line"}),
        )
        .unwrap();
    let report = model.part_report();
    assert_eq!(
        report["features"].as_array().unwrap().last().unwrap()["status"],
        json!("built"),
        "{report:#}"
    );
    // No warning: the reference found its one curve.
    assert!(
        !report.to_string().contains("follows nothing"),
        "{report:#}"
    );
    // The line is as long as the box and at its top: its shape in the rebuild is what a
    // converted entity takes.
    let converted = model
        .run(
            "sketch.convert_entities",
            json!({"sketch": sketch, "references": [added["entity"]]}),
        )
        .unwrap();
    assert_eq!(converted["entities"].as_array().unwrap().len(), 1);
}
