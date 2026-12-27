//! The 3D sketch (ADR-0072) through a real session: the sketch commands, equations between
//! its dimensions, what can be built on it, undo and the file round trip.
#![allow(clippy::unwrap_used)]

use std::path::PathBuf;

use collet_app_core::{KernelChoice, Session};
use collet_commands::Actor;
use serde_json::{Value, json};

struct Model {
    folder: PathBuf,
    session: Session,
    part: Value,
}

impl Model {
    fn new(name: &str) -> Model {
        let folder =
            std::env::temp_dir().join(format!("collet-sketch3d-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        let mut session = Session::create(&folder, "Test").unwrap();
        session.use_kernel(KernelChoice::Mock).unwrap();
        let part = session
            .run(Actor::Cli, "part.create", json!({"name": "Frame"}))
            .unwrap()["id"]
            .clone();
        Model {
            folder,
            session,
            part,
        }
    }

    fn run(&mut self, command: &str, mut params: Value) -> Result<Value, String> {
        params["part"] = self.part.clone();
        self.session
            .run(Actor::Cli, command, params)
            .map_err(|e| e.to_string())
    }

    fn built(&mut self, index: usize) -> Value {
        self.session.rebuild()["parts"][0]["features"][index].clone()
    }

    /// A post D1 = 400 mm high and a rail half as long, from its top along X.
    fn post_and_rail(&mut self) -> Value {
        let sketch = self
            .run("feature.create", json!({"type": "builtin/sketch3d"}))
            .unwrap()["id"]
            .clone();
        self.run(
            "sketch.add",
            json!({"sketch": sketch,
            "entities": [
                {"id": "e_p", "line": {"from": [0, 0, 0], "to": [3, 2, 390]}},
                {"id": "e_r", "line": {"from": [3, 2, 390], "to": [180, 4, 395]}}
            ],
            "constraints": [
                {"id": "c_f", "fix": ["e_p.start"], "at": [0, 0, 0]},
                {"id": "c_z", "along_z": ["e_p"]},
                {"id": "c_j", "coincident": ["e_p.end", "e_r.start"]},
                {"id": "c_x", "along_x": ["e_r"]}
            ],
            "dimensions": [
                {"id": "c_h", "distance": {"of": ["e_p"]}, "value": "400"},
                {"id": "c_w", "distance": {"of": ["e_r"]}, "value": "D1 / 2"}
            ]}),
        )
        .unwrap();
        sketch
    }
}

fn end(built: &Value, line: usize) -> Vec<f64> {
    built["sketch"]["entities"][line]["line"]["to"]
        .as_array()
        .unwrap_or_else(|| panic!("{built}"))
        .iter()
        .map(|v| v.as_f64().unwrap())
        .collect()
}

fn near(got: &[f64], want: [f64; 3]) {
    assert!(
        got.iter().zip(want).all(|(a, b)| (a - b).abs() < 1e-7),
        "{got:?} is not {want:?}"
    );
}

#[test]
fn a_3d_sketch_solves_follows_its_equations_and_round_trips() {
    let mut model = Model::new("solve");
    let sketch = model.post_and_rail();
    let built = model.built(0);
    assert_eq!(built["status"], "built", "{built}");
    assert_eq!(built["sketch"]["space"], true);
    assert_eq!(built["sketch"]["degrees_of_freedom"], 0);
    near(&end(&built, 1), [200.0, 0.0, 400.0]);

    model
        .run(
            "sketch.set_dimension",
            json!({"sketch": sketch, "id": "c_h", "value": "600 mm"}),
        )
        .unwrap();
    near(&end(&model.built(0), 1), [300.0, 0.0, 600.0]);
    model.session.undo().unwrap();
    near(&end(&model.built(0), 1), [200.0, 0.0, 400.0]);

    // A dimension an equation uses is not deleted under it.
    let refused = model
        .run("sketch.remove", json!({"sketch": sketch, "ids": ["c_h"]}))
        .unwrap_err();
    assert!(refused.contains("D1 is used by"), "{refused}");
    // Removing a line takes what refers to it.
    let removed = model
        .run("sketch.remove", json!({"sketch": sketch, "ids": ["e_r"]}))
        .unwrap();
    assert_eq!(removed["removed"], json!(["e_r", "c_j", "c_x", "c_w"]));
    model.session.undo().unwrap();

    model.session.save().unwrap();
    let Model {
        folder, session, ..
    } = model;
    session.close().unwrap();
    let mut again = Session::open(&folder).unwrap();
    again.use_kernel(KernelChoice::Mock).unwrap();
    let built = again.rebuild()["parts"][0]["features"][0].clone();
    near(&end(&built, 1), [200.0, 0.0, 400.0]);
    drop(again);
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn what_needs_a_plane_or_a_profile_says_so() {
    let mut model = Model::new("plane");
    let sketch = model.post_and_rail();
    model
        .run(
            "feature.create",
            json!({"type": "builtin/sketch", "definition": {"plane": {"plane": sketch}}}),
        )
        .unwrap();
    let built = model.built(1);
    assert_eq!(built["status"], "error", "{built}");
    assert!(
        built["message"].as_str().unwrap().contains("no plane"),
        "{built}"
    );
    let flat = model
        .run(
            "sketch.add",
            json!({"sketch": sketch, "entities": [
                {"id": "e_c", "circle": {"center": [0, 0], "radius": 5}}
            ]}),
        )
        .unwrap_err();
    assert!(flat.contains("`point`, `line` or `arc`"), "{flat}");
    let _ = std::fs::remove_dir_all(&model.folder);
}
