//! Block 5, task 11-2: second direction, skipped instances, equal spacing, angle between
//! instances and a face as direction, against closed forms. Skipped without OpenCASCADE.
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

fn rectangle(id: &str, [x, y, w, h]: [f64; 4]) -> Arc<Feature> {
    let corners = [[x, y], [x + w, y], [x + w, y + h], [x, y + h]];
    let sides: Vec<Value> = (0..4)
        .map(|i| json!({"id": format!("e_r{}", i + 1), "line": {"from": corners[i], "to": corners[(i + 1) % 4]}}))
        .collect();
    feature(
        id,
        "builtin/sketch",
        json!({"plane": {"datum": "XY"}, "entities": sides}),
    )
}

/// A 100 × 100 × 2 plate from the origin with a 4 × 4 boss 3 mm proud of it at (2, 2), then
/// the pattern of the boss.
fn part(pattern: Value) -> Part {
    let mut part = Part::new("Plate", "parts/plate");
    part.features = vec![
        rectangle("f_sk", [0.0, 0.0, 100.0, 100.0]),
        feature(
            "f_x0",
            "builtin/extrude",
            json!({"profile": {"sketch": "f_sk"}, "depth": "2 mm"}),
        ),
        rectangle("f_sk2", [2.0, 2.0, 4.0, 4.0]),
        feature(
            "f_x1",
            "builtin/extrude",
            json!({"profile": {"sketch": "f_sk2"}, "depth": "5 mm", "operation": "join"}),
        ),
        feature("f_p1", "builtin/pattern", pattern),
    ];
    part
}

const PLATE: f64 = 100.0 * 100.0 * 2.0;
const BOSS: f64 = 4.0 * 4.0 * 3.0;

fn build(engine: &mut Engine, part: &Part) -> PartState {
    engine
        .rebuild(&Project::new("Test"), part, &Options::default())
        .unwrap()
}

/// The volume, with every feature built.
fn volume(engine: &mut Engine, pattern: Value) -> f64 {
    let state = build(engine, &part(pattern));
    for f in &state.features {
        assert_eq!(f.status, Status::Built, "{}", f.id);
    }
    let bodies = state.bodies();
    assert_eq!(bodies.len(), 1, "one body");
    engine
        .kernel()
        .mass_properties(bodies[0].kernel)
        .unwrap()
        .volume
}

fn grid(extra: Value) -> Value {
    let mut base = json!({"seed": "f_x1", "kind": "linear", "count": "4", "spacing": "10 mm",
        "count2": "3", "spacing2": "20 mm"});
    for (k, v) in extra.as_object().unwrap() {
        base[k] = v.clone();
    }
    base
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-6
}

#[test]
fn a_grid_and_skipped_instances() {
    let Some(mut engine) = engine() else { return };
    assert!(close(
        volume(&mut engine, grid(json!({}))),
        PLATE + 12.0 * BOSS
    ));
    let skipped = grid(json!({"skip": [2, [1, 1], [0, 2], [9, 9]]}));
    assert!(close(volume(&mut engine, skipped), PLATE + 9.0 * BOSS));
}

#[test]
fn equal_spacing_and_reverse() {
    let Some(mut engine) = engine() else { return };
    // 4 instances over 90 mm: 30 mm apart, the last at x = 92, still on the plate.
    let equal = json!({"seed": "f_x1", "count": "4", "spacing": "90 mm", "equal": "yes"});
    assert!(close(volume(&mut engine, equal), PLATE + 4.0 * BOSS));
    // Reversed, the copies leave the plate: several bodies, not one.
    let away = json!({"seed": "f_x1", "count": "2", "spacing": "50 mm", "flip": "yes"});
    let state = build(&mut engine, &part(away));
    assert_eq!(state.bodies().len(), 2);
}

/// The plate's side face at x = 0 has the normal -x, so reversed it steps along +x.
#[test]
fn a_flat_face_gives_the_direction() {
    let Some(mut engine) = engine() else { return };
    let along = json!({"seed": "f_x1", "count": "3", "spacing": "30 mm", "flip": "yes",
        "reference": [{"face": "f_x0/side/e_r4"}]});
    assert!(close(volume(&mut engine, along), PLATE + 3.0 * BOSS));
    // A face names no axis.
    let round = json!({"seed": "f_x1", "count": "3", "kind": "circular",
        "reference": [{"face": "f_x0/side/e_r4"}]});
    let state = build(&mut engine, &part(round));
    assert_ne!(state.features.last().unwrap().status, Status::Built);
}

#[test]
fn angle_between_instances() {
    let Some(mut engine) = engine() else { return };
    // 3 instances, 30 degrees apart about Z: all stay on the plate quadrant.
    let turn = json!({"seed": "f_x1", "kind": "circular", "count": "3", "angle": "20 deg",
        "per_instance": "yes"});
    let v = volume(&mut engine, turn);
    assert!(
        v > PLATE + 2.0 * BOSS && v <= PLATE + 3.0 * BOSS + 1e-6,
        "{v}"
    );
    let over = json!({"seed": "f_x1", "kind": "circular", "count": "5", "angle": "90 deg",
        "per_instance": "yes"});
    let state = build(&mut engine, &part(over));
    assert_ne!(state.features.last().unwrap().status, Status::Built);
}
