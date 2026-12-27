//! Extrude end conditions (R9-3): blind, through all, mid plane and a second direction, for
//! a boss and a cut, against closed forms. Skipped without OpenCASCADE unless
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

/// Volume and centroid Z of the one body.
fn measure(engine: &Engine, state: &PartState) -> (f64, f64) {
    let bodies = state.bodies();
    assert_eq!(bodies.len(), 1);
    let mass = engine.kernel().mass_properties(bodies[0].kernel).unwrap();
    (mass.volume, mass.centroid[2])
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-6
}

fn pad(definition: Value) -> Part {
    part(vec![
        rectangle("f_sk", json!({"datum": "XY"}), [0.0, 0.0, 20.0, 10.0]),
        feature("f_x1", "builtin/extrude", definition),
    ])
}

#[test]
fn two_directions_and_mid_plane() {
    let Some(mut engine) = engine() else {
        return;
    };
    let cases = [
        // Blind 5 up and 3 down: z from −3 to 5.
        (
            json!({"profile": {"sketch": "f_sk"}, "depth": "5 mm", "end2": "blind", "depth2": "3 mm"}),
            8.0,
            1.0,
        ),
        // The same, reversed: z from −5 to 3.
        (
            json!({"profile": {"sketch": "f_sk"}, "depth": "5 mm", "direction": "reverse",
                   "end2": "blind", "depth2": "3 mm"}),
            8.0,
            -1.0,
        ),
        // Mid plane 6: z from −3 to 3.
        (
            json!({"profile": {"sketch": "f_sk"}, "end": "mid_plane", "depth": "6 mm"}),
            6.0,
            0.0,
        ),
        // A file from before end conditions says it this way.
        (
            json!({"profile": {"sketch": "f_sk"}, "depth": "6 mm", "direction": "symmetric"}),
            6.0,
            0.0,
        ),
    ];
    for (definition, height, centre) in cases {
        let state = built(&mut engine, &pad(definition.clone()));
        let (volume, z) = measure(&engine, &state);
        assert!(close(volume, 200.0 * height), "{definition}: {volume}");
        assert!(close(z, centre), "{definition}: centroid z {z}");
    }
}

#[test]
fn an_old_definition_is_kept_as_it_is() {
    let kinds = collet_features::builtin();
    let extrude = kinds
        .get(&FeatureType("builtin/extrude".to_owned()))
        .unwrap();
    let old = json!({"profile": {"sketch": "f_sk"}, "depth": "6 mm", "direction": "symmetric", "operation": "new"});
    let Value::Object(definition) = old.clone() else {
        unreachable!()
    };
    let checked = extrude.check(definition).unwrap();
    assert_eq!(
        serde_json::to_string(&Value::Object(checked)).unwrap(),
        serde_json::to_string(&old).unwrap()
    );
    // Refused: no depth for a blind end, a second direction on a mid plane, a blind second
    // direction without its depth.
    for bad in [
        json!({"profile": {"sketch": "f_sk"}}),
        json!({"profile": {"sketch": "f_sk"}, "end": "mid_plane", "depth": "6 mm", "end2": "blind", "depth2": "1 mm"}),
        json!({"profile": {"sketch": "f_sk"}, "depth": "6 mm", "end2": "blind"}),
    ] {
        let Value::Object(definition) = bad.clone() else {
            unreachable!()
        };
        assert!(extrude.check(definition).is_err(), "{bad}");
    }
}

/// A 40 × 30 × 30 block, then a 20 × 10 rectangle sketched on `plane` and cut by `cut`.
fn block_and_cut(plane: Value, mut cut: Value) -> Part {
    cut["profile"] = json!({"sketch": "f_s2"});
    cut["operation"] = json!("cut");
    part(vec![
        rectangle("f_sk", json!({"datum": "XY"}), [0.0, 0.0, 40.0, 30.0]),
        feature(
            "f_x1",
            "builtin/extrude",
            json!({"profile": {"sketch": "f_sk"}, "depth": "30 mm"}),
        ),
        feature(
            "f_p1",
            "builtin/plane",
            json!({"kind": "offset", "plane": [{"datum": "XY"}], "distance": "15 mm"}),
        ),
        rectangle("f_s2", plane, [10.0, 10.0, 20.0, 10.0]),
        feature("f_x2", "builtin/extrude", cut),
    ])
}

#[test]
fn through_all_cuts_through_every_body() {
    let Some(mut engine) = engine() else {
        return;
    };
    let full = 40.0 * 30.0 * 30.0;
    let hole = 20.0 * 10.0 * 30.0;
    let cases = [
        // From the bottom, up through the block.
        (
            json!({"datum": "XY"}),
            json!({"end": "through_all"}),
            full - hole,
        ),
        // From the top face, down (against its outward normal).
        (
            json!({"face": "f_x1/cap-end"}),
            json!({"end": "through_all", "direction": "reverse"}),
            full - hole,
        ),
        // From the middle, both ways.
        (
            json!({"plane": "f_p1"}),
            json!({"end": "through_all", "end2": "through_all"}),
            full - hole,
        ),
        // From the middle, up only: half the hole.
        (
            json!({"plane": "f_p1"}),
            json!({"end": "through_all"}),
            full - hole / 2.0,
        ),
        // From the middle, 5 up and through all down.
        (
            json!({"plane": "f_p1"}),
            json!({"depth": "5 mm", "end2": "through_all"}),
            full - 20.0 * 10.0 * 20.0,
        ),
    ];
    for (plane, cut, expected) in cases {
        let state = built(&mut engine, &block_and_cut(plane.clone(), cut.clone()));
        let (volume, _) = measure(&engine, &state);
        assert!(
            close(volume, expected),
            "{plane} {cut}: {volume} vs {expected}"
        );
    }
}

#[test]
fn through_all_away_from_the_part_is_an_error() {
    let Some(mut engine) = engine() else {
        return;
    };
    // From the bottom face, along its outward normal (down): nothing is there.
    let part = block_and_cut(
        json!({"face": "f_x1/cap-start"}),
        json!({"end": "through_all"}),
    );
    let state = build(&mut engine, &part);
    let Status::Error(message) = &state.features[4].status else {
        panic!("{:?}", state.features[4].status)
    };
    assert!(message.contains("reverse"), "{message}");
    // The first feature of a part has nothing to go through.
    let state = build(
        &mut engine,
        &pad(json!({"profile": {"sketch": "f_sk"}, "end": "through_all"})),
    );
    assert!(matches!(&state.features[1].status, Status::Error(m) if m.contains("body")));
}

#[test]
fn up_to_surface_and_offset_from_surface() {
    let Some(mut engine) = engine() else {
        return;
    };
    let full = 40.0 * 30.0 * 30.0;
    let area = 20.0 * 10.0;
    let cases = [
        // Up to the plane 15 mm up: half the block's height.
        (
            json!({"end": "up_to_surface", "to": [{"plane": "f_p1"}]}),
            full - area * 15.0,
        ),
        // Up to the top face.
        (
            json!({"end": "up_to_surface", "to": [{"face": "f_x1/cap-end"}]}),
            full - area * 30.0,
        ),
        // 5 mm short of the top face.
        (
            json!({"end": "offset_from_surface", "to": [{"face": "f_x1/cap-end"}],
                   "offset": "5 mm"}),
            full - area * 25.0,
        ),
        // A negative offset goes past the plane.
        (
            json!({"end": "offset_from_surface", "to": [{"plane": "f_p1"}], "offset": "-5 mm"}),
            full - area * 20.0,
        ),
    ];
    for (cut, expected) in cases {
        let state = built(
            &mut engine,
            &block_and_cut(json!({"datum": "XY"}), cut.clone()),
        );
        let (volume, _) = measure(&engine, &state);
        assert!(close(volume, expected), "{cut}: {volume} vs {expected}");
    }

    // The target moves: the block grows to 40 mm and the cut still ends at its top face.
    let mut part = block_and_cut(
        json!({"datum": "XY"}),
        json!({"end": "up_to_surface", "to": [{"face": "f_x1/cap-end"}]}),
    );
    part.features[1] = feature(
        "f_x1",
        "builtin/extrude",
        json!({"profile": {"sketch": "f_sk"}, "depth": "40 mm"}),
    );
    let state = built(&mut engine, &part);
    let (volume, _) = measure(&engine, &state);
    assert!(close(volume, 40.0 * 30.0 * 40.0 - area * 40.0), "{volume}");
}

#[test]
fn up_to_surface_refuses_what_it_cannot_reach() {
    let Some(mut engine) = engine() else {
        return;
    };
    let cases = [
        // The plane is behind the sketch.
        (
            json!({"end": "up_to_surface", "to": [{"plane": "f_p1"}], "direction": "reverse"}),
            "reverse",
        ),
        // A side face is not parallel to the sketch.
        (
            json!({"end": "up_to_surface", "to": [{"face": "f_x1/side/e_r1"}]}),
            "parallel",
        ),
        // The offset reaches back past the sketch.
        (
            json!({"end": "offset_from_surface", "to": [{"plane": "f_p1"}], "offset": "20 mm"}),
            "offset",
        ),
    ];
    for (cut, word) in cases {
        let state = build(
            &mut engine,
            &block_and_cut(json!({"datum": "XY"}), cut.clone()),
        );
        let Status::Error(message) = &state.features[4].status else {
            panic!("{cut}: {:?}", state.features[4].status)
        };
        assert!(message.contains(word), "{cut}: {message}");
    }
    // Missing pieces are refused by the definition check.
    let kinds = collet_features::builtin();
    let extrude = kinds
        .get(&FeatureType("builtin/extrude".to_owned()))
        .unwrap();
    for bad in [
        json!({"profile": {"sketch": "f_sk"}, "end": "up_to_surface"}),
        json!({"profile": {"sketch": "f_sk"}, "end": "offset_from_surface", "to": [{"datum": "XY"}]}),
        json!({"profile": {"sketch": "f_sk"}, "depth": "5 mm", "to": [{"datum": "XY"}]}),
    ] {
        let Value::Object(definition) = bad.clone() else {
            unreachable!()
        };
        assert!(extrude.check(definition).is_err(), "{bad}");
    }
}

/// A 40 × 30 × 30 block (z 0 to 30) with its bottom edge at x = 0 bevelled 10 mm (a slanted
/// face from (x 0, z 10) to (x 10, z 0)), a plane 10 mm below the block, and a boss sketched on
/// that plane over `[x, y, w, h]`.
fn block_and_boss(rect: [f64; 4], boss: Value) -> Part {
    let mut boss = boss;
    boss["profile"] = json!({"sketch": "f_s2"});
    part(vec![
        rectangle("f_sk", json!({"datum": "XY"}), [0.0, 0.0, 40.0, 30.0]),
        feature(
            "f_x1",
            "builtin/extrude",
            json!({"profile": {"sketch": "f_sk"}, "depth": "30 mm"}),
        ),
        feature(
            "f_c1",
            "builtin/chamfer",
            json!({"edges": [{"edge": {"between": ["f_x1/side/e_r4", "f_x1/cap-start"]}}],
                   "distance": "10 mm"}),
        ),
        feature(
            "f_p1",
            "builtin/plane",
            json!({"kind": "offset", "plane": [{"datum": "XY"}], "distance": "-10 mm"}),
        ),
        rectangle("f_s2", json!({"plane": "f_p1"}), rect),
        feature("f_x2", "builtin/extrude", boss),
    ])
}

#[test]
fn up_to_next_ends_on_a_flat_and_on_a_slanted_face() {
    let Some(mut engine) = engine() else {
        return;
    };
    let block = 40.0 * 30.0 * 30.0 - 0.5 * 10.0 * 10.0 * 30.0;
    // Under the flat bottom (x 20 to 30): from z -10 up to z 0, 10 mm of boss.
    let flat = built(
        &mut engine,
        &block_and_boss(
            [20.0, 5.0, 10.0, 20.0],
            json!({"end": "up_to_next", "operation": "join"}),
        ),
    );
    let (volume, _) = measure(&engine, &flat);
    assert!(close(volume, block + 10.0 * 20.0 * 10.0), "flat: {volume}");
    // Under the slanted face (x 0 to 10): the boss ends on z = 10 - x, so its height runs from
    // 20 down to 10: mean 15 over 10 mm of x and 20 mm of y.
    let slanted = built(
        &mut engine,
        &block_and_boss(
            [0.0, 5.0, 10.0, 20.0],
            json!({"end": "up_to_next", "operation": "join"}),
        ),
    );
    let (volume, _) = measure(&engine, &slanted);
    assert!(close(volume, block + 150.0 * 20.0), "slanted: {volume}");
}

#[test]
fn up_to_next_says_so_when_nothing_is_ahead() {
    let Some(mut engine) = engine() else {
        return;
    };
    // Reversed, the boss runs away from the block.
    let state = build(
        &mut engine,
        &block_and_boss(
            [20.0, 5.0, 10.0, 20.0],
            json!({"end": "up_to_next", "operation": "join", "direction": "reverse"}),
        ),
    );
    let Status::Error(message) = &state.features[5].status else {
        panic!("{:?}", state.features[5].status)
    };
    assert!(
        message.contains("reverse") || message.contains("nothing ahead"),
        "{message}"
    );
    // A cut is refused by the definition check.
    let kinds = collet_features::builtin();
    let extrude = kinds
        .get(&FeatureType("builtin/extrude".to_owned()))
        .unwrap();
    let Value::Object(definition) =
        json!({"profile": {"sketch": "f_sk"}, "end": "up_to_next", "operation": "cut"})
    else {
        unreachable!()
    };
    assert!(extrude.check(definition).is_err());
}

#[test]
fn up_to_next_ends_on_a_curved_face() {
    let Some(mut engine) = engine() else {
        return;
    };
    // The bottom edge at x = 0 rounded by 10 mm instead of bevelled: a quarter cylinder with
    // its axis along y at (x 10, z 10). The boss over x 0 to 10 and y 5 to 25 runs from
    // z = -10 up to z = 10 - sqrt(100 - (x - 10)^2).
    let mut part = block_and_boss(
        [0.0, 5.0, 10.0, 20.0],
        json!({"end": "up_to_next", "operation": "join"}),
    );
    part.features[2] = feature(
        "f_c1",
        "builtin/fillet",
        json!({"edges": [{"edge": {"between": ["f_x1/side/e_r4", "f_x1/cap-start"]}}],
               "radius": "10 mm"}),
    );
    let state = built(&mut engine, &part);
    let (volume, _) = measure(&engine, &state);
    let expected = 37000.0 + 250.0 * std::f64::consts::PI;
    assert!(
        (volume - expected).abs() < 1e-4 * expected,
        "{volume} vs {expected}"
    );
}

/// A 40 × 30 rectangle on the XY plane, extruded by `definition` (the profile is filled in).
fn wall(mut definition: Value) -> Part {
    definition["profile"] = json!({"sketch": "f_sk"});
    part(vec![
        rectangle("f_sk", json!({"datum": "XY"}), [0.0, 0.0, 40.0, 30.0]),
        feature("f_x1", "builtin/extrude", definition),
    ])
}

fn assert_solid(engine: &Engine, state: &PartState, volume: f64) {
    let (got, _) = measure(engine, state);
    assert!(close(got, volume), "{got} vs {volume}");
    let body = &state.bodies()[0];
    let validity = engine.kernel().check(body.kernel).unwrap();
    assert!(validity.valid && validity.closed, "{validity:?}");
}

/// A closed thin cut through a block leaves the island in the middle as its own body.
/// The volumes together are the block minus the wall.
fn assert_volumes(engine: &Engine, state: &PartState, volume: f64) {
    let bodies = state.bodies();
    assert!(!bodies.is_empty());
    let mut total = 0.0;
    for body in bodies {
        let validity = engine.kernel().check(body.kernel).unwrap();
        assert!(validity.valid && validity.closed, "{validity:?}");
        total += engine.kernel().mass_properties(body.kernel).unwrap().volume;
    }
    assert!(close(total, volume), "{total} vs {volume}");
}

#[test]
fn a_thin_wall_has_the_closed_form_volume() {
    let Some(mut engine) = engine() else {
        return;
    };
    // 40 × 30 rectangle, thickness 2, depth 10. Offsetting by d changes each side by d,
    // so the width and height change by 2d.
    let cases = [
        // Mid: 1 mm each side. Outer 42 × 32, inner 38 × 28.
        (
            json!({"depth": "10 mm", "thin": "mid", "thickness": "2 mm"}),
            (42.0 * 32.0 - 38.0 * 28.0) * 10.0,
        ),
        // One side, inward (the default). Outer is the sketch, inner 36 × 26.
        (
            json!({"depth": "10 mm", "thin": "one_side", "thickness": "2 mm"}),
            (40.0 * 30.0 - 36.0 * 26.0) * 10.0,
        ),
        // One side, the other way. Outer 44 × 34, inner is the sketch.
        (
            json!({"depth": "10 mm", "thin": "one_side", "thickness": "2 mm", "thin_flip": "yes"}),
            (44.0 * 34.0 - 40.0 * 30.0) * 10.0,
        ),
        // Two sides: 2 inward and 1 outward. Outer 42 × 32, inner 36 × 26.
        (
            json!({"depth": "10 mm", "thin": "two_sides", "thickness": "2 mm", "thickness2": "1 mm"}),
            (42.0 * 32.0 - 36.0 * 26.0) * 10.0,
        ),
        // The same mid wall, 10 forward and 5 back.
        (
            json!({"depth": "10 mm", "end2": "blind", "depth2": "5 mm", "thin": "mid", "thickness": "2 mm"}),
            (42.0 * 32.0 - 38.0 * 28.0) * 15.0,
        ),
    ];
    // The property manager writes thickness on a solid extrude too. It stays a solid.
    let solid = built(
        &mut engine,
        &wall(json!({"depth": "10 mm", "thickness": "2 mm", "thickness2": "2 mm"})),
    );
    assert_solid(&engine, &solid, 40.0 * 30.0 * 10.0);

    for (definition, volume) in cases {
        let state = built(&mut engine, &wall(definition.clone()));
        assert_solid(&engine, &state, volume);
        let names = state.bodies()[0].names.listing();
        assert!(
            names.iter().any(|name| name.contains("side/e_r1out")),
            "{definition}: {names:?}"
        );
        assert!(
            names.iter().any(|name| name.contains("side/e_r1in")),
            "{definition}: {names:?}"
        );
    }
}

#[test]
fn an_open_chain_makes_a_thin_wall_and_a_solid_extrude_refuses_it() {
    let Some(mut engine) = engine() else {
        return;
    };
    // L: (0,0) → (40,0) → (40,20). Mid thickness 2 is a strip of area 120
    // (centreline 60 × 2; the mitre at the corner adds nothing).
    let chain = json!({
        "profile": {"sketch": "f_sk", "chains": [["e_a1", "e_a2"]]},
        "depth": "10 mm",
        "thin": "mid",
        "thickness": "2 mm"
    });
    let sketch = feature(
        "f_sk",
        "builtin/sketch",
        json!({
            "plane": {"datum": "XY"},
            "entities": [
                {"id": "e_a1", "line": {"from": [0, 0], "to": [40, 0]}},
                {"id": "e_a2", "line": {"from": [40, 0], "to": [40, 20]}}
            ]
        }),
    );
    let state = built(
        &mut engine,
        &part(vec![
            sketch.clone(),
            feature("f_x1", "builtin/extrude", chain),
        ]),
    );
    assert_solid(&engine, &state, 120.0 * 10.0);
    let names = state.bodies()[0].names.listing();
    for side in [
        "side/e_a1out",
        "side/e_a1in",
        "side/e_a2cape",
        "side/e_a1caps",
    ] {
        assert!(
            names.iter().any(|name| name.contains(side)),
            "{side} in {names:?}"
        );
    }

    // One side, to the left of travel: the inside of the corner, area 60×2 − 2².
    let left = json!({
        "profile": {"sketch": "f_sk", "chains": [["e_a1", "e_a2"]]},
        "depth": "10 mm",
        "thin": "one_side",
        "thickness": "2 mm"
    });
    let state = built(
        &mut engine,
        &part(vec![
            sketch.clone(),
            feature("f_x1", "builtin/extrude", left),
        ]),
    );
    assert_solid(&engine, &state, (60.0 * 2.0 - 4.0) * 10.0);

    // The other side: the outside of the corner, area 60×2 + 2².
    let right = json!({
        "profile": {"sketch": "f_sk", "chains": [["e_a1", "e_a2"]]},
        "depth": "10 mm",
        "thin": "one_side",
        "thickness": "2 mm",
        "thin_flip": "yes"
    });
    let state = built(
        &mut engine,
        &part(vec![
            sketch.clone(),
            feature("f_x1", "builtin/extrude", right),
        ]),
    );
    assert_solid(&engine, &state, (60.0 * 2.0 + 4.0) * 10.0);

    // Without thin, the open chain is not a region.
    let solid = json!({"profile": {"sketch": "f_sk"}, "depth": "10 mm"});
    let state = build(
        &mut engine,
        &part(vec![sketch, feature("f_x1", "builtin/extrude", solid)]),
    );
    let Status::Error(message) = &state.features[1].status else {
        panic!("{:?}", state.features[1].status)
    };
    assert!(message.contains("open"), "{message}");
}

#[test]
fn a_thin_cut_goes_through_all_both_ways() {
    let Some(mut engine) = engine() else {
        return;
    };
    // A 50 × 40 × 10 block. A 40 × 30 wall of thickness 2, centred, sketched 5 mm in from
    // the corner so the whole wall (1 mm outside the rectangle) is inside the block.
    // Wall area 42×32 − 38×28 = 280, through the 10 mm, from a plane in the middle, both ways.
    // The ring separates the inner block, so the part has two bodies.
    let block = 50.0 * 40.0 * 10.0;
    let removed = (42.0 * 32.0 - 38.0 * 28.0) * 10.0;
    let cut = part(vec![
        rectangle("f_sk", json!({"datum": "XY"}), [0.0, 0.0, 50.0, 40.0]),
        feature(
            "f_x1",
            "builtin/extrude",
            json!({"profile": {"sketch": "f_sk"}, "depth": "10 mm"}),
        ),
        feature(
            "f_p1",
            "builtin/plane",
            json!({"kind": "offset", "plane": [{"datum": "XY"}], "distance": "5 mm"}),
        ),
        rectangle("f_s2", json!({"plane": "f_p1"}), [5.0, 5.0, 40.0, 30.0]),
        feature(
            "f_x2",
            "builtin/extrude",
            json!({
                "profile": {"sketch": "f_s2"},
                "end": "through_all",
                "end2": "through_all",
                "thin": "mid",
                "thickness": "2 mm",
                "operation": "cut"
            }),
        ),
    ]);
    let state = built(&mut engine, &cut);
    assert_volumes(&engine, &state, block - removed);
}
