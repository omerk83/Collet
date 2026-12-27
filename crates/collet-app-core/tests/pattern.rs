//! The pattern feature (R10-1): linear and circular, boss and cut, against closed forms. Skipped without OpenCASCADE unless
//! `COLLET_REQUIRE_KERNELS` names it.
#![allow(clippy::unwrap_used)]

use std::sync::Arc;

use collet_core::FeatureId;
use collet_doc::{Feature, FeatureType, Part, Project};
use collet_rebuild::{Engine, Options, PartState, Status};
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

/// A sketch of a `w` × `h` rectangle from (`x`, `y`) on `plane`.
fn rectangle(id: &str, plane: Value, [x, y, w, h]: [f64; 4]) -> Arc<Feature> {
    let corners = [[x, y], [x + w, y], [x + w, y + h], [x, y + h]];
    let sides: Vec<Value> = (0..4)
        .map(|i| json!({"id": format!("e_r{}", i + 1), "line": {"from": corners[i], "to": corners[(i + 1) % 4]}}))
        .collect();
    feature(
        id,
        "builtin/sketch",
        json!({"plane": plane, "entities": sides}),
    )
}

fn part(features: Vec<Arc<Feature>>) -> Part {
    let mut part = Part::new("Block", "parts/block");
    part.features = features;
    part
}

fn build(engine: &mut Engine, part: &Part) -> PartState {
    engine
        .rebuild(&Project::new("Test"), part, &Options::default())
        .unwrap()
}

fn built(engine: &mut Engine, part: &Part) -> PartState {
    let state = build(engine, part);
    for f in &state.features {
        assert_eq!(f.status, Status::Built, "{}", f.id);
    }
    state
}

fn volume(engine: &Engine, state: &PartState) -> f64 {
    let bodies = state.bodies();
    assert_eq!(bodies.len(), 1, "one body");
    engine
        .kernel()
        .mass_properties(bodies[0].kernel)
        .unwrap()
        .volume
}

fn plate_and_seed(
    plate: [f64; 4],
    seed: [f64; 4],
    operation: &str,
    depth: &str,
) -> Vec<Arc<Feature>> {
    vec![
        rectangle("f_sk", json!({"datum": "XY"}), plate),
        feature(
            "f_x0",
            "builtin/extrude",
            json!({"profile": {"sketch": "f_sk"}, "depth": "2 mm"}),
        ),
        rectangle("f_sk2", json!({"datum": "XY"}), seed),
        feature(
            "f_x1",
            "builtin/extrude",
            json!({"profile": {"sketch": "f_sk2"}, "depth": depth, "operation": operation}),
        ),
    ]
}

fn with_pattern(mut features: Vec<Arc<Feature>>, definition: Value) -> Part {
    features.push(feature("f_p1", "builtin/pattern", definition));
    part(features)
}

#[test]
fn linear_boss() {
    let Some(mut engine) = engine() else { return };
    let features = plate_and_seed([0.0, 0.0, 60.0, 10.0], [2.0, 3.0, 4.0, 4.0], "join", "5 mm");
    let part = with_pattern(
        features,
        json!({"seed": "f_x1", "kind": "linear", "count": "4", "direction": "x", "spacing": "15 mm"}),
    );
    let state = built(&mut engine, &part);
    // The plate, and four bosses standing 3 mm above it.
    assert!(close(volume(&engine, &state), 1200.0 + 4.0 * 16.0 * 3.0));
}

#[test]
fn circular_boss() {
    let Some(mut engine) = engine() else { return };
    let features = plate_and_seed(
        [-20.0, -20.0, 40.0, 40.0],
        [10.0, 0.0, 4.0, 4.0],
        "join",
        "5 mm",
    );
    let part = with_pattern(
        features,
        json!({"seed": "f_x1", "kind": "circular", "count": "4", "axis": "z", "angle": "360 deg"}),
    );
    let state = built(&mut engine, &part);
    assert!(close(volume(&engine, &state), 3200.0 + 4.0 * 16.0 * 3.0));
}

#[test]
fn linear_cut() {
    let Some(mut engine) = engine() else { return };
    let features = plate_and_seed([0.0, 0.0, 60.0, 10.0], [2.0, 3.0, 4.0, 4.0], "cut", "2 mm");
    let part = with_pattern(
        features,
        json!({"seed": "f_x1", "kind": "linear", "count": "3", "direction": "x", "spacing": "20 mm"}),
    );
    let state = built(&mut engine, &part);
    assert!(close(volume(&engine, &state), 1200.0 - 3.0 * 16.0 * 2.0));
}

#[test]
fn a_bad_seed_is_an_error_not_a_guess() {
    let Some(mut engine) = engine() else { return };
    let features = plate_and_seed([0.0, 0.0, 60.0, 10.0], [2.0, 3.0, 4.0, 4.0], "join", "5 mm");
    for seed in ["f_nope", "f_sk2"] {
        let part = with_pattern(
            features.clone(),
            json!({"seed": seed, "kind": "linear", "count": "3", "spacing": "15 mm"}),
        );
        let state = build(&mut engine, &part);
        let last = state.features.last().unwrap();
        assert_ne!(last.status, Status::Built, "{seed}");
    }
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-6
}

#[test]
fn mirror_boss_and_cut() {
    let Some(mut engine) = engine() else { return };
    // A boss off the YZ plane doubles; a cut of the same kind doubles its removal.
    let boss = plate_and_seed(
        [-30.0, 0.0, 60.0, 10.0],
        [2.0, 3.0, 4.0, 4.0],
        "join",
        "5 mm",
    );
    let mut part = boss;
    part.push(feature(
        "f_m1",
        "builtin/mirror",
        json!({"seed": "f_x1", "plane": {"datum": "YZ"}}),
    ));
    let state = built(&mut engine, &self::part(part));
    assert!(close(volume(&engine, &state), 1200.0 + 2.0 * 48.0));
    let cut = plate_and_seed(
        [-30.0, 0.0, 60.0, 10.0],
        [2.0, 3.0, 4.0, 4.0],
        "cut",
        "2 mm",
    );
    let mut part = cut;
    part.push(feature(
        "f_m1",
        "builtin/mirror",
        json!({"seed": "f_x1", "plane": {"datum": "YZ"}}),
    ));
    let state = built(&mut engine, &self::part(part));
    assert!(close(volume(&engine, &state), 1200.0 - 2.0 * 32.0));
}

/// The picked axis of a circular pattern need not pass through the origin: a reference axis
/// at x = 30, y = 5 turns the boss at x = 2..6 half way round onto x = 54..58.
#[test]
fn circular_about_a_reference_axis_off_the_origin() {
    let Some(mut engine) = engine() else { return };
    let mut features = plate_and_seed([0.0, 0.0, 60.0, 10.0], [2.0, 3.0, 4.0, 4.0], "join", "5 mm");
    features.push(feature(
        "f_pa",
        "builtin/plane",
        json!({"kind": "offset", "plane": [{"datum": "YZ"}], "distance": "30 mm"}),
    ));
    features.push(feature(
        "f_pb",
        "builtin/plane",
        json!({"kind": "offset", "plane": [{"datum": "XZ"}], "distance": "-5 mm"}),
    ));
    features.push(feature(
        "f_ax",
        "builtin/axis",
        json!({"kind": "planes", "plane": [{"plane": "f_pa"}, {"plane": "f_pb"}]}),
    ));
    let part = with_pattern(
        features,
        json!({"seed": "f_x1", "reference": [{"plane": "f_ax"}], "kind": "circular", "count": "2"}),
    );
    let state = built(&mut engine, &part);
    assert!(close(volume(&engine, &state), 1200.0 + 2.0 * 16.0 * 3.0));
    // About the origin the second boss would leave the plate and the part would be two
    // bodies; one body of this volume means it landed on the plate.
}
