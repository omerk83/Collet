//! A fillet or chamfer that is given a face (`edges_of`) works on all its edges, and keeps
//! doing so when the model changes. Needs a kernel that can blend (OpenCASCADE); skipped
//! without one unless `COLLET_REQUIRE_KERNELS` names it.
#![allow(clippy::unwrap_used)]

use std::f64::consts::PI;

use collet_app_core::{KernelChoice, Session};
use collet_commands::Actor;
use serde_json::{Value, json};

const LENGTH: f64 = 40.0;
const WIDTH: f64 = 20.0;

struct Model {
    session: Session,
    part: Value,
    block: String,
}

impl Model {
    fn new(name: &str) -> Option<Model> {
        let dir =
            std::env::temp_dir().join(format!("collet-faceblend-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut session = Session::create(&dir, "Face blend").unwrap();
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
            .run(Actor::Cli, "part.create", json!({"name": "Block"}))
            .unwrap()["id"]
            .clone();
        let mut model = Model {
            session,
            part,
            block: String::new(),
        };
        model
            .run("parameter.set", json!({"name": "height", "expr": "10 mm"}))
            .unwrap();
        let corners = [[0.0, 0.0], [LENGTH, 0.0], [LENGTH, WIDTH], [0.0, WIDTH]];
        let lines: Vec<Value> = (0..4)
            .map(|i| {
                json!({"id": format!("e_b{}", i + 1),
                       "line": {"from": corners[i], "to": corners[(i + 1) % 4]}})
            })
            .collect();
        let sketch = model.create(
            "builtin/sketch",
            json!({"plane": {"datum": "XY"}, "entities": lines}),
        );
        model.block = model
            .create(
                "builtin/extrude",
                json!({"profile": {"sketch": sketch}, "depth": "height"}),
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

    /// The face of the top of the block, as an input of a fillet or chamfer stores it.
    fn top(&self) -> Value {
        json!({"query": {"edges_of": {"face": format!("{}/cap-end", self.block)}}})
    }

    /// The vertical edge between two sides of the block.
    fn upright(&self, a: &str, b: &str) -> Value {
        json!({"edge": {"between": [
            format!("{}/side/{a}", self.block),
            format!("{}/side/{b}", self.block)
        ]}})
    }

    /// One edge of the top face.
    fn top_edge(&self, side: &str) -> Value {
        json!({"edge": {"between": [
            format!("{}/side/{side}", self.block),
            format!("{}/cap-end", self.block)
        ]}})
    }

    fn volume(&mut self) -> f64 {
        let part = self.session.rebuild()["parts"][0].clone();
        let bodies = part["bodies"].as_array().unwrap();
        assert_eq!(bodies.len(), 1, "{part:#}");
        assert_eq!(bodies[0]["valid"], json!(true), "{part:#}");
        bodies[0]["volume"].as_f64().unwrap()
    }
}

fn near(actual: f64, expected: f64) {
    assert!(
        (actual - expected).abs() <= 1e-6 * expected,
        "{actual} is not {expected}"
    );
}

/// The volume of a block with the four edges of its top face rounded by `r`: the two
/// rounded edges at a corner meet in a mitre, which is counted once.
fn rounded(height: f64, r: f64) -> f64 {
    let strips = (1.0 - PI / 4.0) * r * r * 2.0 * (LENGTH + WIDTH);
    let corners = 4.0 * r.powi(3) * (5.0 / 3.0 - PI / 2.0);
    LENGTH * WIDTH * height - strips + corners
}

/// The same with a bevel of `d`.
fn bevelled(height: f64, d: f64) -> f64 {
    LENGTH * WIDTH * height - d * d / 2.0 * 2.0 * (LENGTH + WIDTH) + 4.0 * d.powi(3) / 3.0
}

#[test]
fn a_fillet_given_the_top_face_rounds_its_four_edges_and_follows_the_height() {
    let Some(mut m) = Model::new("fillet") else {
        return;
    };
    let top = m.top();
    m.create("builtin/fillet", json!({"edges": [top], "radius": "1 mm"}));
    near(m.volume(), rounded(10.0, 1.0));
    m.run("parameter.set", json!({"name": "height", "expr": "25 mm"}))
        .unwrap();
    near(m.volume(), rounded(25.0, 1.0));
}

#[test]
fn an_edge_of_the_picked_face_is_not_rounded_twice() {
    let Some(mut m) = Model::new("twice") else {
        return;
    };
    let top = m.top();
    // One of the same four edges, named on its own, next to the face.
    let side = |edge: &str| format!("{}/side/{edge}", m.block);
    let edge = json!({"edge": {"between": [side("e_b1"), format!("{}/cap-end", m.block)]}});
    m.create(
        "builtin/fillet",
        json!({"edges": [edge, top], "radius": "1 mm"}),
    );
    near(m.volume(), rounded(10.0, 1.0));
}

#[test]
fn a_chamfer_given_the_top_face_bevels_its_four_edges() {
    let Some(mut m) = Model::new("chamfer") else {
        return;
    };
    let top = m.top();
    m.create(
        "builtin/chamfer",
        json!({"edges": [top], "distance": "1 mm"}),
    );
    near(m.volume(), bevelled(10.0, 1.0));
}

/// Volume of a block with four vertical edges rounded, two at `r1` and two at `r2`.
fn two_radii(height: f64, r1: f64, r2: f64) -> f64 {
    let strip = |r: f64| (1.0 - PI / 4.0) * r * r * height;
    LENGTH * WIDTH * height - 2.0 * strip(r1) - 2.0 * strip(r2)
}

#[test]
fn an_old_fillet_definition_is_kept_as_it_is() {
    let kinds = collet_features::builtin();
    let fillet = kinds
        .get(&collet_doc::FeatureType("builtin/fillet".to_owned()))
        .unwrap();
    let old = json!({"edges": [{"edge": {"between": ["f_aaaaaaa1/side/e_a1", "f_aaaaaaa1/side/e_a2"]}}], "radius": "2 mm"});
    let Value::Object(definition) = old.clone() else {
        unreachable!()
    };
    let checked = fillet.check(definition).unwrap();
    assert_eq!(
        serde_json::to_string(&Value::Object(checked)).unwrap(),
        serde_json::to_string(&old).unwrap()
    );
    let chamfer = kinds
        .get(&collet_doc::FeatureType("builtin/chamfer".to_owned()))
        .unwrap();
    let old = json!({"edges": [{"edge": {"between": ["f_aaaaaaa1/side/e_a1", "f_aaaaaaa1/side/e_a2"]}}], "distance": "1 mm"});
    let Value::Object(definition) = old.clone() else {
        unreachable!()
    };
    let checked = chamfer.check(definition).unwrap();
    assert_eq!(
        serde_json::to_string(&Value::Object(checked)).unwrap(),
        serde_json::to_string(&old).unwrap()
    );
    for bad in [
        json!({"edges": [{"edge": {"between": ["f_aaaaaaa1/side/e_a1", "f_aaaaaaa1/side/e_a2"]}}], "radius": "2 mm", "edges2": [{"edge": {"between": ["f_aaaaaaa1/side/e_a3", "f_aaaaaaa1/side/e_a4"]}}]}),
        json!({"edges": [{"edge": {"between": ["f_aaaaaaa1/side/e_a1", "f_aaaaaaa1/side/e_a2"]}}], "distance": "1 mm", "style": "two_distances"}),
        json!({"edges": [{"edge": {"between": ["f_aaaaaaa1/side/e_a1", "f_aaaaaaa1/side/e_a2"]}}], "distance": "1 mm", "style": "distance_angle"}),
        json!({"edges": [{"edge": {"between": ["f_aaaaaaa1/side/e_a1", "f_aaaaaaa1/side/e_a2"]}}], "distance": "1 mm", "style": "two_distances", "angle": "30 deg"}),
    ] {
        let Value::Object(definition) = bad.clone() else {
            unreachable!()
        };
        let kind = if bad.get("radius").is_some() {
            fillet
        } else {
            chamfer
        };
        assert!(kind.check(definition).is_err(), "{bad}");
    }
    // The panel writes unused second sizes; they do not change an equal fillet or chamfer.
    let extra_fillet = json!({"edges": [{"edge": {"between": ["f_aaaaaaa1/side/e_a1", "f_aaaaaaa1/side/e_a2"]}}], "radius": "2 mm", "radius2": "1 mm"});
    let Value::Object(definition) = extra_fillet else {
        unreachable!()
    };
    assert!(fillet.check(definition).is_ok());
    let extra_chamfer = json!({"edges": [{"edge": {"between": ["f_aaaaaaa1/side/e_a1", "f_aaaaaaa1/side/e_a2"]}}], "distance": "1 mm", "distance2": "2 mm", "angle": "45 deg"});
    let Value::Object(definition) = extra_chamfer else {
        unreachable!()
    };
    assert!(chamfer.check(definition).is_ok());
}

#[test]
fn a_two_radius_fillet_has_the_closed_form_volume() {
    let Some(mut m) = Model::new("two-radius") else {
        return;
    };
    m.create(
        "builtin/fillet",
        json!({
            "edges": [m.upright("e_b1", "e_b2"), m.upright("e_b2", "e_b3")],
            "radius": "2 mm",
            "edges2": [m.upright("e_b3", "e_b4"), m.upright("e_b4", "e_b1")],
            "radius2": "1 mm"
        }),
    );
    near(m.volume(), two_radii(10.0, 2.0, 1.0));
    // One radius on all four would not match: this fails if fillet_each is not used.
    assert!((m.volume() - two_radii(10.0, 2.0, 2.0)).abs() > 1.0);
    m.run("parameter.set", json!({"name": "height", "expr": "25 mm"}))
        .unwrap();
    near(m.volume(), two_radii(25.0, 2.0, 1.0));
}

#[test]
fn a_chamfer_with_two_distances_cuts_a_right_triangle() {
    let Some(mut m) = Model::new("two-dist") else {
        return;
    };
    m.create(
        "builtin/chamfer",
        json!({
            "edges": [m.top_edge("e_b1")],
            "style": "two_distances",
            "distance": "2 mm",
            "distance2": "1 mm"
        }),
    );
    // A prism of a right triangle with legs 2 and 1, along the 40 mm edge.
    near(m.volume(), LENGTH * WIDTH * 10.0 - 0.5 * 2.0 * 1.0 * LENGTH);
}

#[test]
fn a_chamfer_with_distance_and_angle_cuts_the_closed_form() {
    let Some(mut m) = Model::new("dist-angle") else {
        return;
    };
    m.create(
        "builtin/chamfer",
        json!({
            "edges": [m.top_edge("e_b1")],
            "style": "distance_angle",
            "distance": "2 mm",
            "angle": "30 deg"
        }),
    );
    // Legs 2 and 2·tan(30°), along 40 mm, whichever face the distance is measured on.
    let other = 2.0 * 30f64.to_radians().tan();
    near(
        m.volume(),
        LENGTH * WIDTH * 10.0 - 0.5 * 2.0 * other * LENGTH,
    );
}
