//! Draft while extruding (R9-10): a boss and a cut with a draft angle, inward and outward,
//! against closed forms. Skipped without OpenCASCADE unless `COLLET_REQUIRE_KERNELS` names it.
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

fn build(engine: &mut Engine, features: Vec<Arc<Feature>>) -> PartState {
    let mut part = Part::new("Block", "parts/block");
    part.features = features;
    engine
        .rebuild(&Project::new("Test"), &part, &Options::default())
        .unwrap()
}

fn volume(engine: &Engine, state: &PartState) -> f64 {
    let bodies = state.bodies();
    assert_eq!(bodies.len(), 1);
    let validity = engine.kernel().check(bodies[0].kernel).unwrap();
    assert!(validity.valid && validity.closed, "{validity:?}");
    engine
        .kernel()
        .mass_properties(bodies[0].kernel)
        .unwrap()
        .volume
}

/// A `w` by `d` section drafted by `t` (tangent of the angle) per millimetre, over `h`: the
/// section is `(w - 2zt)(d - 2zt)`; a negative `t` widens it.
fn drafted_volume(w: f64, d: f64, h: f64, t: f64) -> f64 {
    w * d * h - (w + d) * t * h * h + 4.0 * t * t * h * h * h / 3.0
}

fn pad(extra: Value) -> Vec<Arc<Feature>> {
    let mut definition = json!({"profile": {"sketch": "f_sk"}, "depth": "10 mm"});
    for (key, value) in extra.as_object().unwrap() {
        definition[key] = value.clone();
    }
    vec![
        rectangle("f_sk", [0.0, 0.0, 20.0, 10.0]),
        feature("f_x1", "builtin/extrude", definition),
    ]
}

#[test]
fn a_boss_drafted_inward_is_a_frustum() {
    let Some(mut engine) = engine() else { return };
    let state = build(&mut engine, pad(json!({"draft": "5 deg"})));
    assert!(state.features.iter().all(|f| f.status == Status::Built));
    let want = drafted_volume(20.0, 10.0, 10.0, 5f64.to_radians().tan());
    let got = volume(&engine, &state);
    assert!((got - want).abs() < 1e-6 * want, "{got} against {want}");
    // Not the straight block.
    assert!((got - 2000.0).abs() > 50.0);
}

#[test]
fn a_boss_drafted_outward_widens() {
    let Some(mut engine) = engine() else { return };
    let state = build(
        &mut engine,
        pad(json!({"draft": "5 deg", "draft_outward": "yes"})),
    );
    assert!(state.features.iter().all(|f| f.status == Status::Built));
    let want = drafted_volume(20.0, 10.0, 10.0, -5f64.to_radians().tan());
    let got = volume(&engine, &state);
    assert!((got - want).abs() < 1e-6 * want, "{got} against {want}");
    assert!(got > 2000.0);
}

#[test]
fn a_reverse_sweep_is_drafted_the_same_way() {
    let Some(mut engine) = engine() else { return };
    let state = build(
        &mut engine,
        pad(json!({"draft": "5 deg", "direction": "reverse"})),
    );
    assert!(state.features.iter().all(|f| f.status == Status::Built));
    let want = drafted_volume(20.0, 10.0, 10.0, 5f64.to_radians().tan());
    let got = volume(&engine, &state);
    assert!((got - want).abs() < 1e-6 * want, "{got} against {want}");
}

#[test]
fn a_cut_with_draft_removes_a_frustum() {
    let Some(mut engine) = engine() else { return };
    let mut features = vec![
        rectangle("f_sk0", [0.0, 0.0, 40.0, 30.0]),
        feature(
            "f_x0",
            "builtin/extrude",
            json!({"profile": {"sketch": "f_sk0"}, "depth": "20 mm"}),
        ),
        rectangle("f_sk", [10.0, 10.0, 20.0, 10.0]),
    ];
    features.push(feature(
        "f_x1",
        "builtin/extrude",
        json!({"profile": {"sketch": "f_sk"}, "depth": "10 mm", "operation": "cut",
               "draft": "5 deg"}),
    ));
    let state = build(&mut engine, features);
    assert!(state.features.iter().all(|f| f.status == Status::Built));
    let removed = drafted_volume(20.0, 10.0, 10.0, 5f64.to_radians().tan());
    let want = 24000.0 - removed;
    let got = volume(&engine, &state);
    assert!((got - want).abs() < 1e-6 * want, "{got} against {want}");
}

#[test]
fn a_draft_that_cannot_be_applied_fails_with_a_reason() {
    let Some(mut engine) = engine() else { return };
    for (extra, expect) in [
        (json!({"draft": "90 deg"}), "less than 90"),
        (json!({"draft": "0 deg"}), "more than 0"),
        (
            json!({"draft": "5 deg", "end": "mid_plane"}),
            "one direction",
        ),
        (
            json!({"draft": "5 deg", "end2": "blind", "depth2": "5 mm"}),
            "one direction",
        ),
        // Narrowing 50 degrees over 10 mm closes a 10 mm wide section.
        (json!({"draft": "70 deg"}), ""),
    ] {
        let state = build(&mut engine, pad(extra.clone()));
        let last = state.features.last().unwrap();
        let Status::Error(message) = &last.status else {
            panic!("{extra}: {:?}", last.status)
        };
        assert!(message.contains(expect), "{extra}: {message}");
    }
}
