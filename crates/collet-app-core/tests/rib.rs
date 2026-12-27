//! Ribs (task 12-4) against closed forms. Skipped without OpenCASCADE unless
//! `COLLET_REQUIRE_KERNELS` names it.
#![allow(clippy::unwrap_used)]

use std::sync::Arc;

use collet_core::FeatureId;
use collet_doc::{Feature, FeatureType, Part, Project};
use collet_kernel_api::shuffle::Shuffled;
use collet_kernel_api::{FaceId, KernelAdapter};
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

fn kernel() -> Option<Box<dyn KernelAdapter>> {
    let kernel = collet_kernel_occt::open();
    if kernel.is_none() {
        let required = std::env::var("COLLET_REQUIRE_KERNELS").unwrap_or_default();
        assert!(
            !required.split(',').any(|k| k.trim() == "occt"),
            "COLLET_REQUIRE_KERNELS names occt, but this build does not have it"
        );
    }
    kernel
}

fn engine(kernel: Box<dyn KernelAdapter>) -> Engine {
    Engine::new(kernel, Arc::new(collet_features::builtin()))
}

fn line(id: &str, from: [f64; 2], to: [f64; 2]) -> Value {
    json!({"id": id, "line": {"from": from, "to": to}})
}

fn sketch(id: &str, datum: &str, entities: Vec<Value>) -> Arc<Feature> {
    feature(
        id,
        "builtin/sketch",
        json!({"plane": {"datum": datum}, "entities": entities}),
    )
}

/// An L-shaped bracket, 30 mm wide: a 60 x 10 floor and a 10 x 40 wall above it.
const BRACKET: f64 = 30_000.0;

fn bracket(profile: Vec<Value>, rib: Value) -> Vec<Arc<Feature>> {
    let p = [
        [0.0, 0.0],
        [60.0, 0.0],
        [60.0, 10.0],
        [10.0, 10.0],
        [10.0, 50.0],
        [0.0, 50.0],
    ];
    let outline = (0..6)
        .map(|i| line(&format!("e_a{}", i + 1), p[i], p[(i + 1) % 6]))
        .collect();
    let mut definition = json!({"profile": {"sketch": "f_s2"}, "thickness": "4 mm"});
    for (k, v) in rib.as_object().unwrap() {
        definition[k] = v.clone();
    }
    vec![
        sketch("f_s1", "XZ", outline),
        feature(
            "f_x1",
            "builtin/extrude",
            json!({"profile": {"sketch": "f_s1"}, "end": "mid_plane", "depth": "30 mm"}),
        ),
        sketch("f_s2", "XZ", profile),
        feature("f_r1", "builtin/rib", definition),
    ]
}

fn build(engine: &mut Engine, features: Vec<Arc<Feature>>) -> PartState {
    let mut part = Part::new("Bracket", "parts/bracket");
    part.features = features;
    engine
        .rebuild(&Project::new("Test"), &part, &Options::default())
        .unwrap()
}

/// The volume of the one valid body, and its sorted face names.
fn built(engine: &mut Engine, features: Vec<Arc<Feature>>) -> (f64, Vec<String>) {
    let state = build(engine, features);
    for f in &state.features {
        assert_eq!(f.status, Status::Built, "{} {f:?}", f.id);
    }
    let bodies = state.bodies();
    assert_eq!(bodies.len(), 1);
    let body = &bodies[0];
    let validity = engine.kernel().check(body.kernel).unwrap();
    assert!(validity.valid && validity.closed);
    let mut names: Vec<String> = (0..body.topology.faces.len())
        .map(|i| body.names.face(FaceId(i as u32)).unwrap().name.to_string())
        .collect();
    names.sort();
    let volume = engine.kernel().mass_properties(body.kernel).unwrap().volume;
    (volume, names)
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-6 * b
}

/// The gusset under the line from (10, 40) to (40, 10): a 30 x 30 right triangle, 4 thick.
const GUSSET: f64 = 450.0 * 4.0;

#[test]
fn a_gusset_fills_the_corner_whichever_way_the_line_is_drawn() {
    let Some(k) = kernel() else { return };
    let mut engine = engine(k);
    for (from, to) in [
        ([10.0, 40.0], [40.0, 10.0]),
        ([40.0, 10.0], [10.0, 40.0]),
        // Running on into the wall and the floor: trimmed there.
        ([5.0, 45.0], [45.0, 5.0]),
    ] {
        for flip in ["no", "yes"] {
            let rib = json!({"flip": flip});
            let (volume, _) = built(&mut engine, bracket(vec![line("e_b1", from, to)], rib));
            assert!(close(volume, BRACKET + GUSSET), "{from:?} {flip}: {volume}");
        }
    }
}

#[test]
fn the_thickness_goes_on_either_side_of_the_sketch_plane() {
    let Some(k) = kernel() else { return };
    let mut engine = engine(k);
    for side in ["mid", "first", "second"] {
        let rib = json!({"side": side});
        let profile = vec![line("e_b1", [10.0, 40.0], [40.0, 10.0])];
        let (volume, _) = built(&mut engine, bracket(profile, rib));
        assert!(close(volume, BRACKET + GUSSET), "{side}: {volume}");
    }
}

#[test]
fn a_chain_normal_to_the_sketch_runs_to_the_floor() {
    let Some(k) = kernel() else { return };
    let mut engine = engine(k);
    // On XY at z = 0 the floor's underside; a plane 30 up, a bent wall seen from above.
    let mut features = bracket(vec![line("e_b1", [10.0, 40.0], [40.0, 10.0])], json!({}));
    features.push(feature(
        "f_p",
        "builtin/plane",
        json!({"plane": [{"datum": "XY"}], "distance": "30 mm"}),
    ));
    features.push(feature(
        "f_s3",
        "builtin/sketch",
        json!({"plane": {"plane": "f_p"}, "entities": [
            line("e_c1", [10.0, 8.0], [30.0, 8.0]),
            line("e_c2", [30.0, 8.0], [30.0, 15.0]),
        ]}),
    ));
    features.push(feature(
        "f_r2",
        "builtin/rib",
        json!({"profile": {"sketch": "f_s3"}, "thickness": "2 mm", "direction": "normal"}),
    ));
    let (volume, _) = built(&mut engine, features);
    // A mid wall along an L: 2 mm x (20 + 7) mm of centre line (the mitre adds what the
    // inner corner loses), 20 mm from the plane down to the floor.
    assert!(
        close(volume, BRACKET + GUSSET + 2.0 * 27.0 * 20.0),
        "{volume}"
    );
}

#[test]
fn a_rib_that_cannot_end_on_the_body_fails() {
    let Some(k) = kernel() else { return };
    let mut engine = engine(k);
    for (profile, rib) in [
        // Above the wall: nothing either way.
        (
            vec![line("e_b1", [20.0, 60.0], [40.0, 60.0])],
            json!({"direction": "normal"}),
        ),
        // Past the end of the floor: part of the sweep misses.
        (vec![line("e_b1", [10.0, 40.0], [80.0, 10.0])], json!({})),
        // A closed profile.
        (
            vec![
                line("e_b1", [10.0, 40.0], [40.0, 10.0]),
                line("e_b2", [40.0, 10.0], [40.0, 40.0]),
                line("e_b3", [40.0, 40.0], [10.0, 40.0]),
            ],
            json!({}),
        ),
    ] {
        let state = build(&mut engine, bracket(profile.clone(), rib));
        let last = state.features.last().unwrap();
        assert_ne!(last.status, Status::Built, "{profile:?}");
    }
}

#[test]
fn rib_faces_keep_their_names_when_the_kernel_renumbers() {
    let Some(k) = kernel() else { return };
    let profile = || vec![line("e_b1", [10.0, 40.0], [40.0, 10.0])];
    let (volume, names) = built(&mut engine(k), bracket(profile(), json!({})));
    for seed in [7u64, 42, 999] {
        let shuffled = Box::new(Shuffled::new(kernel().unwrap(), seed));
        let (other, other_names) = built(&mut engine(shuffled), bracket(profile(), json!({})));
        assert!(close(other, volume));
        assert_eq!(other_names, names, "seed {seed}");
    }
}
