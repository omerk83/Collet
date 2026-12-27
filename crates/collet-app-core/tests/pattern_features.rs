//! Patterns and mirrors of holes and ribs (issue 268): each copy is the seed feature built
//! again where the copy lies. Against closed forms; skipped without OpenCASCADE.
#![allow(clippy::unwrap_used)]

use std::f64::consts::PI;
use std::sync::Arc;

use collet_core::FeatureId;
use collet_doc::{Feature, FeatureType, Part, Project};
use collet_rebuild::{Engine, Options, Status};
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

fn line(id: &str, from: [f64; 2], to: [f64; 2]) -> Value {
    json!({"id": id, "line": {"from": from, "to": to}})
}

fn sketch(id: &str, plane: Value, entities: Vec<Value>) -> Arc<Feature> {
    feature(
        id,
        "builtin/sketch",
        json!({"plane": plane, "entities": entities}),
    )
}

fn polygon(id: &str, datum: &str, corners: &[[f64; 2]]) -> Arc<Feature> {
    let sides = (0..corners.len())
        .map(|i| {
            line(
                &format!("e_r{}", i + 1),
                corners[i],
                corners[(i + 1) % corners.len()],
            )
        })
        .collect();
    sketch(id, json!({"datum": datum}), sides)
}

/// The volume of the one body, with every feature built.
fn volume(engine: &mut Engine, features: Vec<Arc<Feature>>) -> f64 {
    let mut part = Part::new("Part", "parts/part");
    part.features = features;
    let state = engine
        .rebuild(&Project::new("Test"), &part, &Options::default())
        .unwrap();
    for f in &state.features {
        assert_eq!(f.status, Status::Built, "{} {f:?}", f.id);
    }
    let bodies = state.bodies();
    assert_eq!(bodies.len(), 1, "one body");
    engine
        .kernel()
        .mass_properties(bodies[0].kernel)
        .unwrap()
        .volume
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-6 * b
}

const BLOCK: f64 = 40.0 * 30.0 * 20.0;
/// The area of an M6 clearance hole.
const HOLE: f64 = PI * 6.6 * 6.6 / 4.0;

/// A 40 × 30 × 20 block with a pocket 15 deep from below under x < 20, one hole at (10, 15)
/// from the top, then `last`.
fn drilled(end: &str, last: Arc<Feature>) -> Vec<Arc<Feature>> {
    vec![
        polygon(
            "f_sk",
            "XY",
            &[[0.0, 0.0], [40.0, 0.0], [40.0, 30.0], [0.0, 30.0]],
        ),
        feature(
            "f_x1",
            "builtin/extrude",
            json!({"profile": {"sketch": "f_sk"}, "depth": "20 mm"}),
        ),
        polygon(
            "f_sk2",
            "XY",
            &[[0.0, 0.0], [20.0, 0.0], [20.0, 30.0], [0.0, 30.0]],
        ),
        feature(
            "f_x2",
            "builtin/extrude",
            json!({"profile": {"sketch": "f_sk2"}, "depth": "15 mm", "operation": "cut"}),
        ),
        feature(
            "f_pl",
            "builtin/plane",
            json!({"plane": [{"datum": "XY"}], "distance": "20 mm"}),
        ),
        sketch(
            "f_p",
            json!({"plane": "f_pl"}),
            vec![json!({"id": "e_h1", "point": {"at": [10.0, 15.0]}})],
        ),
        feature(
            "f_h",
            "builtin/hole",
            json!({"points": {"sketch": "f_p"}, "end": end}),
        ),
        last,
    ]
}

const POCKET: f64 = 20.0 * 30.0 * 15.0;

fn pattern() -> Arc<Feature> {
    feature(
        "f_pat",
        "builtin/pattern",
        json!({"seed": "f_h", "count": "2", "spacing": "20 mm"}),
    )
}

#[test]
fn a_pattern_of_a_hole() {
    let Some(mut engine) = engine() else { return };
    // The first hole goes through the 5 mm roof of the pocket, the copy through 20 mm.
    let expected = BLOCK - POCKET - 25.0 * HOLE;
    for end in ["through", "up_to_next"] {
        let got = volume(&mut engine, drilled(end, pattern()));
        assert!(close(got, expected), "{end}: {got} {expected}");
    }
}

#[test]
fn a_mirror_of_a_hole() {
    let Some(mut engine) = engine() else { return };
    let plane = feature(
        "f_mp",
        "builtin/plane",
        json!({"plane": [{"datum": "YZ"}], "distance": "20 mm"}),
    );
    let mirror = feature(
        "f_m",
        "builtin/mirror",
        json!({"seed": "f_h", "plane": {"plane": "f_mp"}}),
    );
    for end in ["through", "up_to_next"] {
        let mut features = drilled(end, mirror.clone());
        features.insert(features.len() - 1, plane.clone());
        let expected = BLOCK - POCKET - 25.0 * HOLE;
        let got = volume(&mut engine, features);
        assert!(close(got, expected), "{end}: {got} {expected}");
    }
}

/// An L-shaped bracket, 30 mm wide, with a 2 mm gusset rib on a plane at y = -8, then
/// `last`.
fn ribbed(last: Arc<Feature>) -> Vec<Arc<Feature>> {
    vec![
        polygon(
            "f_s1",
            "XZ",
            &[
                [0.0, 0.0],
                [60.0, 0.0],
                [60.0, 10.0],
                [10.0, 10.0],
                [10.0, 50.0],
                [0.0, 50.0],
            ],
        ),
        feature(
            "f_x1",
            "builtin/extrude",
            json!({"profile": {"sketch": "f_s1"}, "end": "mid_plane", "depth": "30 mm"}),
        ),
        // XZ looks along -Y, so this plane lies at y = -8.
        feature(
            "f_pl",
            "builtin/plane",
            json!({"plane": [{"datum": "XZ"}], "distance": "8 mm"}),
        ),
        sketch(
            "f_s2",
            json!({"plane": "f_pl"}),
            vec![line("e_b1", [10.0, 40.0], [40.0, 10.0])],
        ),
        feature(
            "f_r1",
            "builtin/rib",
            json!({"profile": {"sketch": "f_s2"}, "thickness": "2 mm"}),
        ),
        last,
    ]
}

/// The bracket with two gussets: each a 30 × 30 right triangle, 2 thick.
const TWO_RIBS: f64 = 30_000.0 + 2.0 * 450.0 * 2.0;

#[test]
fn a_pattern_of_a_rib() {
    let Some(mut engine) = engine() else { return };
    let along = feature(
        "f_pat",
        "builtin/pattern",
        json!({"seed": "f_r1", "count": "2", "direction": "y", "spacing": "16 mm"}),
    );
    let got = volume(&mut engine, ribbed(along));
    assert!(close(got, TWO_RIBS), "{got}");
}

#[test]
fn a_mirror_of_a_rib() {
    let Some(mut engine) = engine() else { return };
    let mirror = feature(
        "f_m",
        "builtin/mirror",
        json!({"seed": "f_r1", "plane": {"datum": "XZ"}}),
    );
    let got = volume(&mut engine, ribbed(mirror));
    assert!(close(got, TWO_RIBS), "{got}");
}

/// The volumes of the bodies a mirror of a whole block makes, the block reaching from
/// `from` to `to` in x, mirrored about the YZ plane.
fn mirrored_block(from: f64, to: f64, merge: &str) -> Option<Vec<f64>> {
    let mut engine = engine()?;
    let mut part = Part::new("Part", "parts/part");
    part.features = vec![
        polygon(
            "f_sk",
            "XY",
            &[[from, 0.0], [to, 0.0], [to, 30.0], [from, 30.0]],
        ),
        feature(
            "f_x1",
            "builtin/extrude",
            json!({"profile": {"sketch": "f_sk"}, "depth": "20 mm"}),
        ),
        feature(
            "f_m1",
            "builtin/mirror",
            json!({"repeat": "bodies", "merge": merge, "plane": {"datum": "YZ"},
                   "bodies": [{"face": "f_x1/cap-end",
                               "body": {"feature": "f_x1", "slot": 0}}]}),
        ),
    ];
    let state = engine
        .rebuild(&Project::new("Test"), &part, &Options::default())
        .unwrap();
    for f in &state.features {
        assert_eq!(f.status, Status::Built, "{} {f:?}", f.id);
    }
    let kernel = engine.kernel();
    Some(
        state
            .bodies()
            .iter()
            .map(|b| kernel.mass_properties(b.kernel).unwrap().volume)
            .collect(),
    )
}

#[test]
fn a_mirrored_body_merges_only_where_it_touches() {
    // The block is 30 × 20 across x.
    let across = 30.0 * 20.0;
    for (from, to, merge, expected) in [
        (10.0, 50.0, "yes", vec![40.0, 40.0]),
        (10.0, 50.0, "no", vec![40.0, 40.0]),
        (0.0, 40.0, "yes", vec![80.0]),
        (-10.0, 30.0, "yes", vec![60.0]),
        (-10.0, 30.0, "no", vec![40.0, 40.0]),
    ] {
        let Some(found) = mirrored_block(from, to, merge) else {
            return;
        };
        assert_eq!(
            found.len(),
            expected.len(),
            "{from} {to} {merge}: {found:?}"
        );
        for (volume, length) in found.iter().zip(expected) {
            assert!(
                close(*volume, length * across),
                "{from} {to} {merge}: {volume}"
            );
        }
    }
}
