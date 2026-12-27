//! Reference planes (`builtin/plane`, ADR-0029): each kind gives the plane the closed form
//! says, and a sketch on one builds where it should. Skipped without OpenCASCADE unless
//! `COLLET_REQUIRE_KERNELS` names it. The offset, mid and three-point kinds, and following an
//! edit upstream, are in the corpus case `ref-planes`.
#![allow(clippy::unwrap_used)]

use std::f64::consts::PI;
use std::sync::Arc;

use collet_core::FeatureId;
use collet_doc::{Feature, FeatureType, Part, Project};
use collet_rebuild::{Engine, Options, PartState, Plane, Status};
use serde_json::{Value, json};

fn feature(id: &str, kind: &str, definition: Value) -> Arc<Feature> {
    let Value::Object(definition) = definition else {
        panic!("object")
    };
    let mut f = Feature::new(FeatureType(kind.to_owned()), id, definition);
    f.id = FeatureId::parse(id).unwrap();
    Arc::new(f)
}

fn engine() -> Option<Engine> {
    let Some(kernel) = collet_kernel_occt::open() else {
        let required = std::env::var("COLLET_REQUIRE_KERNELS").unwrap_or_default();
        assert!(
            !required.split(',').any(|k| k.trim() == "occt"),
            "COLLET_REQUIRE_KERNELS names occt, but this build does not have it"
        );
        eprintln!("skipped: this build has no OpenCASCADE kernel (see docs/building.md)");
        return None;
    };
    Some(Engine::new(kernel, Arc::new(collet_features::builtin())))
}

/// A 40 × 30 × 20 block from the origin, then `more`.
fn block(more: Vec<Arc<Feature>>) -> Part {
    let corners = [[0.0, 0.0], [40.0, 0.0], [40.0, 30.0], [0.0, 30.0]];
    let sides: Vec<Value> = (0..4)
        .map(|i| json!({"id": format!("e_a{}", i + 1), "line": {"from": corners[i], "to": corners[(i + 1) % 4]}}))
        .collect();
    let mut part = Part::new("Block", "parts/block");
    part.features = vec![
        feature(
            "f_sk",
            "builtin/sketch",
            json!({"plane": {"datum": "XY"}, "entities": sides}),
        ),
        feature(
            "f_x1",
            "builtin/extrude",
            json!({"profile": {"sketch": "f_sk"}, "depth": "20 mm"}),
        ),
    ];
    part.features.extend(more);
    part
}

fn rebuild(engine: &mut Engine, part: &Part) -> PartState {
    let state = engine
        .rebuild(&Project::new("Test"), part, &Options::default())
        .unwrap();
    for f in &state.features {
        assert_eq!(f.status, Status::Built, "{}", f.id);
    }
    state
}

fn plane_of(state: &PartState, id: &str) -> Plane {
    let id = FeatureId::parse(id).unwrap();
    state
        .features
        .iter()
        .find(|f| f.id == id)
        .and_then(|f| f.sketch.as_ref())
        .map(|s| s.plane)
        .expect("the plane feature published a plane")
}

fn near(a: [f64; 3], b: [f64; 3]) -> bool {
    (0..3).all(|i| (a[i] - b[i]).abs() < 1e-9)
}

fn side(a: &str) -> String {
    format!("f_x1/side/{a}")
}

/// The top edge along X at y = 0, and the corner vertices of the top face.
fn top_front_edge() -> Value {
    json!({"edge": {"between": [side("e_a1"), "f_x1/cap-end"]}})
}

fn corner(a: &str, b: &str) -> Value {
    json!({"vertex": {"of": [side(a), side(b), "f_x1/cap-end"]}})
}

#[test]
fn an_angle_plane_turns_about_the_edge() {
    let Some(mut engine) = engine() else {
        return;
    };
    for (angle, normal) in [
        (90.0f64, [0.0, -1.0, 0.0]),
        (
            30.0,
            [0.0, -(30f64.to_radians().sin()), 30f64.to_radians().cos()],
        ),
    ] {
        let part = block(vec![feature(
            "f_p1",
            "builtin/plane",
            json!({"kind": "angle", "plane": [{"face": "f_x1/cap-end"}],
                   "edge": [top_front_edge()], "angle": format!("{angle} deg")}),
        )]);
        let plane = plane_of(&rebuild(&mut engine, &part), "f_p1");
        assert!(near(plane.normal, normal), "{angle}: {:?}", plane.normal);
        assert!(near(plane.origin, [0.0, 0.0, 20.0]), "{:?}", plane.origin);
    }
}

#[test]
fn a_sketch_on_an_angle_plane_cuts_where_the_closed_form_says() {
    let Some(mut engine) = engine() else {
        return;
    };
    // At 90° the plane is the front face (normal −Y), sketch X along X and Y up. A circle of
    // radius 5 at (20, −10) is centred on the front face at height 10; cutting 10 mm against
    // the normal drills into the block.
    let part = block(vec![
        feature(
            "f_p1",
            "builtin/plane",
            json!({"kind": "angle", "plane": [{"face": "f_x1/cap-end"}],
                   "edge": [top_front_edge()], "angle": "90 deg"}),
        ),
        feature(
            "f_s2",
            "builtin/sketch",
            json!({"plane": {"plane": "f_p1"},
                   "entities": [{"id": "e_c1", "circle": {"center": [20, -10], "radius": 5}}]}),
        ),
        feature(
            "f_x2",
            "builtin/extrude",
            json!({"profile": {"sketch": "f_s2"}, "depth": "10 mm",
                   "direction": "reverse", "operation": "cut"}),
        ),
    ]);
    let state = rebuild(&mut engine, &part);
    let body = state.bodies()[0].kernel;
    let mass = engine.kernel().mass_properties(body).unwrap();
    let expected = 24000.0 - PI * 25.0 * 10.0;
    assert!(
        (mass.volume - expected).abs() < 1e-6,
        "{} vs {expected}",
        mass.volume
    );
}

#[test]
fn parallel_normal_and_flip() {
    let Some(mut engine) = engine() else {
        return;
    };
    let part = block(vec![
        // Parallel to XY through the top corner at (40, 30, 20).
        feature(
            "f_p1",
            "builtin/plane",
            json!({"kind": "parallel", "plane": [{"datum": "XY"}], "points": [corner("e_a2", "e_a3")]}),
        ),
        // Normal to the vertical edge at x = 40, y = 0, through its top end.
        feature(
            "f_p2",
            "builtin/plane",
            json!({"kind": "normal",
                   "edge": [{"edge": {"between": [side("e_a1"), side("e_a2")]}}],
                   "points": [corner("e_a1", "e_a2")]}),
        ),
        // The same, flipped.
        feature(
            "f_p3",
            "builtin/plane",
            json!({"kind": "normal", "flip": "yes",
                   "edge": [{"edge": {"between": [side("e_a1"), side("e_a2")]}}],
                   "points": [corner("e_a1", "e_a2")]}),
        ),
        // Offset 5 mm below a plane feature, flipped.
        feature(
            "f_p4",
            "builtin/plane",
            json!({"kind": "offset", "plane": [{"plane": "f_p1"}], "distance": "5 mm", "flip": "yes"}),
        ),
    ]);
    let state = rebuild(&mut engine, &part);
    let p1 = plane_of(&state, "f_p1");
    assert!(near(p1.normal, [0.0, 0.0, 1.0]) && (p1.origin[2] - 20.0).abs() < 1e-9);
    let p2 = plane_of(&state, "f_p2");
    assert!(near(p2.normal, [0.0, 0.0, 1.0]), "{:?}", p2.normal);
    assert!(near(p2.origin, [40.0, 0.0, 20.0]), "{:?}", p2.origin);
    let p3 = plane_of(&state, "f_p3");
    assert!(near(p3.normal, [0.0, 0.0, -1.0]), "{:?}", p3.normal);
    let p4 = plane_of(&state, "f_p4");
    assert!((p4.origin[2] - 15.0).abs() < 1e-9, "{:?}", p4.origin);
}

#[test]
fn a_wrong_definition_is_refused() {
    let Some(mut engine) = engine() else {
        return;
    };
    let kinds = collet_features::builtin();
    let check = |definition: Value| {
        let Value::Object(d) = definition else {
            unreachable!()
        };
        kinds
            .get(&FeatureType("builtin/plane".to_owned()))
            .unwrap()
            .check(d)
    };
    assert!(check(json!({"kind": "offset", "plane": [{"datum": "XY"}]})).is_err());
    assert!(check(json!({"kind": "points", "points": []})).is_err());
    assert!(check(json!({"kind": "mid", "plane": [{"datum": "XY"}]})).is_err());
    assert!(
        check(json!({"kind": "offset", "plane": [{"datum": "XZ"}], "distance": "5 mm"})).is_ok()
    );
    // Two planes that are not parallel have no mid plane.
    let part = block(vec![feature(
        "f_p1",
        "builtin/plane",
        json!({"kind": "mid", "plane": [{"datum": "XY"}, {"datum": "YZ"}]}),
    )]);
    let state = engine
        .rebuild(&Project::new("Test"), &part, &Options::default())
        .unwrap();
    assert!(matches!(&state.features[2].status, Status::Error(m) if m.contains("parallel")));
}
