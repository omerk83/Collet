//! Holes (task 11-3): up to next, drill point, inch and PEM and custom sizes, plug and
//! teardrop, against closed forms. Skipped without OpenCASCADE unless
//! `COLLET_REQUIRE_KERNELS` names it.
#![allow(clippy::unwrap_used)]

use std::f64::consts::{FRAC_PI_4, PI};
use std::sync::Arc;

use collet_core::FeatureId;
use collet_doc::{Feature, FeatureType, Part, Project};
use collet_rebuild::{Engine, Options, ParamKind, PartState, Status};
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

fn sketch(id: &str, plane: Value, entities: Vec<Value>) -> Arc<Feature> {
    feature(
        id,
        "builtin/sketch",
        json!({"plane": plane, "entities": entities}),
    )
}

/// A `w` × `h` rectangle from (`x`, `y`) on `plane`.
fn rectangle(id: &str, plane: Value, [x, y, w, h]: [f64; 4]) -> Arc<Feature> {
    let corners = [[x, y], [x + w, y], [x + w, y + h], [x, y + h]];
    let sides = (0..4)
        .map(|i| json!({"id": format!("e_r{}", i + 1), "line": {"from": corners[i], "to": corners[(i + 1) % 4]}}))
        .collect();
    sketch(id, plane, sides)
}

fn point(id: &str, at: [f64; 2]) -> Value {
    json!({"id": id, "point": {"at": at}})
}

/// A 40 × 30 × 20 block with its bottom on XY, a point sketch on its top at (20, 15), and
/// the hole `hole`.
fn drilled(hole: Value) -> Vec<Arc<Feature>> {
    let mut definition = json!({"points": {"sketch": "f_p"}, "flip": "no"});
    for (k, v) in hole.as_object().unwrap() {
        definition[k] = v.clone();
    }
    vec![
        rectangle("f_sk", json!({"datum": "XY"}), [0.0, 0.0, 40.0, 30.0]),
        feature(
            "f_x1",
            "builtin/extrude",
            json!({"profile": {"sketch": "f_sk"}, "depth": "20 mm"}),
        ),
        feature(
            "f_pl",
            "builtin/plane",
            json!({"plane": [{"datum": "XY"}], "distance": "20 mm"}),
        ),
        sketch(
            "f_p",
            json!({"plane": "f_pl"}),
            vec![point("e_h1", [20.0, 15.0])],
        ),
        feature("f_h", "builtin/hole", definition),
    ]
}

const BLOCK: f64 = 40.0 * 30.0 * 20.0;

fn build(engine: &mut Engine, features: Vec<Arc<Feature>>) -> PartState {
    let mut part = Part::new("Block", "parts/block");
    part.features = features;
    engine
        .rebuild(&Project::new("Test"), &part, &Options::default())
        .unwrap()
}

fn built(engine: &mut Engine, features: Vec<Arc<Feature>>) -> PartState {
    let state = build(engine, features);
    for f in &state.features {
        assert_eq!(f.status, Status::Built, "{}", f.id);
    }
    state
}

/// The volumes of the bodies, largest first.
fn volumes(engine: &Engine, state: &PartState) -> Vec<f64> {
    let mut out: Vec<f64> = state
        .bodies()
        .iter()
        .map(|b| engine.kernel().mass_properties(b.kernel).unwrap().volume)
        .collect();
    out.sort_by(|a, b| b.total_cmp(a));
    out
}

fn removed(engine: &mut Engine, hole: Value) -> f64 {
    let state = built(engine, drilled(hole));
    let volumes = volumes(engine, &state);
    assert_eq!(volumes.len(), 1);
    BLOCK - volumes[0]
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-6 * b.abs().max(1.0)
}

fn cylinder(d: f64, h: f64) -> f64 {
    PI * d * d / 4.0 * h
}

#[test]
fn a_drill_point_goes_below_the_depth() {
    let Some(mut engine) = engine() else {
        return;
    };
    let flat = removed(&mut engine, json!({"end": "blind", "depth": "10 mm"}));
    assert!(close(flat, cylinder(6.6, 10.0)), "{flat}");
    for degrees in [118.0_f64, 135.0] {
        let tipped = removed(
            &mut engine,
            json!({"end": "blind", "depth": "10 mm", "point": format!("{degrees}")}),
        );
        let tip = 3.3 / (degrees / 2.0).to_radians().tan();
        let want = cylinder(6.6, 10.0) + cylinder(6.6, tip) / 3.0;
        assert!(close(tipped, want), "{degrees}: {tipped} {want}");
    }
    // A through hole has no point, whatever the file says.
    let through = removed(&mut engine, json!({"point": "118"}));
    assert!(close(through, cylinder(6.6, 20.0)), "{through}");
}

#[test]
fn inch_pem_and_custom_sizes() {
    let Some(mut engine) = engine() else {
        return;
    };
    let got = removed(&mut engine, json!({"size": "1/4-20"}));
    assert!(close(got, cylinder(0.281 * 25.4, 20.0)), "{got}");
    let got = removed(&mut engine, json!({"size": "1/4-20", "kind": "tapped"}));
    assert!(close(got, cylinder(0.201 * 25.4, 20.0)), "{got}");
    let got = removed(&mut engine, json!({"size": "M3", "kind": "pem"}));
    assert!(close(got, cylinder(4.22, 20.0)), "{got}");
    let got = removed(&mut engine, json!({"size": "custom", "diameter": "7.5 mm"}));
    assert!(close(got, cylinder(7.5, 20.0)), "{got}");
    let got = removed(
        &mut engine,
        json!({"size": "custom", "kind": "counterbore", "diameter": "4 mm",
               "bore_diameter": "9 mm", "bore_depth": "3 mm"}),
    );
    let want = cylinder(4.0, 17.0) + cylinder(9.0, 3.0);
    assert!(close(got, want), "{got} {want}");
    // An inch countersink is 82 degrees: a cone from the head to the hole.
    let got = removed(
        &mut engine,
        json!({"size": "1/4-20", "kind": "countersink"}),
    );
    let (big, r) = (0.531 * 25.4 / 2.0, 0.281 * 25.4 / 2.0);
    let down = (big - r) / 41.0_f64.to_radians().tan();
    let want = PI * r * r * (20.0 - down) + PI * down / 3.0 * (big * big + big * r + r * r);
    assert!(close(got, want), "{got} {want}");
    let got = removed(
        &mut engine,
        json!({"size": "custom", "kind": "countersink", "diameter": "4 mm",
               "sink_diameter": "10 mm", "sink_angle": "120 deg"}),
    );
    let down = 3.0 / 60.0_f64.to_radians().tan();
    let want = PI * 4.0 * (20.0 - down) + PI * down / 3.0 * (25.0 + 10.0 + 4.0);
    assert!(close(got, want), "{got} {want}");
}

#[test]
fn definitions_that_do_not_add_up_are_refused() {
    let kinds = collet_features::builtin();
    let hole = kinds.get(&FeatureType("builtin/hole".to_owned())).unwrap();
    for bad in [
        json!({"points": {"sketch": "f_p"}, "size": "custom"}),
        json!({"points": {"sketch": "f_p"}, "size": "custom", "kind": "pem", "diameter": "4 mm"}),
        json!({"points": {"sketch": "f_p"}, "size": "M12", "kind": "pem"}),
        json!({"points": {"sketch": "f_p"}, "skip": "yes"}),
    ] {
        let Value::Object(definition) = bad.clone() else {
            unreachable!()
        };
        assert!(hole.check(definition).is_err(), "{bad}");
    }
}

/// Two 5 mm walls with a 10 mm gap between them (z 0..5 and 15..20), drilled from above.
fn walls(hole: Value) -> Vec<Arc<Feature>> {
    let mut features = drilled(hole);
    // Cut a slot through the middle of the block, before the hole.
    let slot = vec![
        rectangle("f_s3", json!({"datum": "XZ"}), [-1.0, 5.0, 42.0, 10.0]),
        feature(
            "f_x3",
            "builtin/extrude",
            json!({"profile": {"sketch": "f_s3"}, "operation": "cut", "end": "mid_plane",
                   "depth": "80 mm"}),
        ),
    ];
    features.splice(2..2, slot);
    features
}

#[test]
fn up_to_next_stops_after_the_first_wall() {
    let Some(mut engine) = engine() else {
        return;
    };
    let slotted = BLOCK - 40.0 * 30.0 * 10.0;
    let state = built(&mut engine, walls(json!({"end": "up_to_next"})));
    let v = volumes(&engine, &state);
    // The two walls stay two bodies; only the upper one is drilled.
    let total: f64 = v.iter().sum();
    assert!(close(slotted - total, cylinder(6.6, 5.0)), "{v:?}");
    let state = built(&mut engine, walls(json!({})));
    let total: f64 = volumes(&engine, &state).iter().sum();
    assert!(close(slotted - total, cylinder(6.6, 10.0)), "{total}");
    // In a solid block it is a through hole.
    let got = removed(&mut engine, json!({"end": "up_to_next"}));
    assert!(close(got, cylinder(6.6, 20.0)), "{got}");
    // Pointing away from the part there is nothing to reach.
    let state = build(
        &mut engine,
        drilled(json!({"end": "up_to_next", "flip": "yes"})),
    );
    let hole = state.features.last().unwrap();
    assert!(matches!(hole.status, Status::Error(_)), "{:?}", hole.status);
}

#[test]
fn a_sunk_bolt_gets_a_plug() {
    let Some(mut engine) = engine() else {
        return;
    };
    let state = built(
        &mut engine,
        drilled(json!({"kind": "counterbore", "size": "M6", "plug": "2 mm"})),
    );
    let v = volumes(&engine, &state);
    assert_eq!(v.len(), 2, "{v:?}");
    // M6: counterbore 11 × 6.8, sunk 2 deeper; the plug is 0.1 smaller on the radius.
    let hole = cylinder(11.0, 8.8) + cylinder(6.6, 20.0 - 8.8);
    assert!(close(v[0], BLOCK - hole), "{v:?}");
    assert!(close(v[1], cylinder(10.8, 2.0)), "{v:?}");
}

#[test]
fn a_counterbore_sinks_deeper_with_no_plug() {
    let Some(mut engine) = engine() else {
        return;
    };
    let definition = json!({"kind": "counterbore", "size": "M6", "recess": "2 mm"});
    let state = built(&mut engine, drilled(definition));
    let v = volumes(&engine, &state);
    // One body: M6's 11 mm counterbore 6.8 deep, sunk 2 more.
    assert_eq!(v.len(), 1, "{v:?}");
    let hole = cylinder(11.0, 8.8) + cylinder(6.6, 20.0 - 8.8);
    assert!(close(v[0], BLOCK - hole), "{v:?}");
}

#[test]
fn a_closed_pocket_hides_the_screw_head() {
    let Some(mut engine) = engine() else {
        return;
    };
    let definition = json!({"kind": "counterbore", "size": "M6", "plug": "2 mm",
                            "plug_closed": "yes"});
    let state = built(&mut engine, drilled(definition));
    let v = volumes(&engine, &state);
    // One body: 2 mm left whole, then the 11 mm pocket 6.8 deep and the hole below it.
    assert_eq!(v.len(), 1, "{v:?}");
    let hole = cylinder(11.0, 6.8) + cylinder(6.6, 20.0 - 8.8);
    assert!(close(v[0], BLOCK - hole), "{v:?}");
}

#[test]
fn the_added_sizes_drill_their_table_holes() {
    let Some(mut engine) = engine() else {
        return;
    };
    for (size, diameter) in [("M2.5", 2.9), ("7/16-14", 0.46875 * 25.4)] {
        let state = built(&mut engine, drilled(json!({"size": size})));
        let v = volumes(&engine, &state);
        assert!(
            close(v[0], BLOCK - cylinder(diameter, 20.0)),
            "{size}: {v:?}"
        );
    }
}

#[test]
fn a_horizontal_hole_gets_a_teardrop_roof() {
    let Some(mut engine) = engine() else {
        return;
    };
    let features = |extra: Value| {
        let mut features = drilled(json!({}));
        features.truncate(2);
        features.push(sketch(
            "f_p",
            json!({"datum": "XZ"}),
            vec![point("e_h1", [20.0, 10.0])],
        ));
        let mut definition = json!({"points": {"sketch": "f_p"}, "teardrop": "yes"});
        for (k, v) in extra.as_object().unwrap() {
            definition[k] = v.clone();
        }
        features.push(feature("f_h", "builtin/hole", definition));
        features
    };
    // Through the 30 mm width: XZ faces −Y, and holes go against the normal.
    let state = built(&mut engine, features(json!({})));
    let got = BLOCK - volumes(&engine, &state)[0];
    let r = 3.3;
    // Three quarters of the circle, and the square the two tangents close over the rest.
    let area = 3.0 * FRAC_PI_4 * r * r + r * r;
    assert!(close(got, area * 30.0), "{got} {}", area * 30.0);
    // The roof is up: the hole's highest point is at sqrt(2) r above its centre.
    let body = state.bodies()[0].kernel;
    let mesh = engine
        .kernel()
        .tessellate(
            body,
            &collet_kernel_api::TessTol {
                linear: 0.01,
                angular: 0.1,
            },
        )
        .unwrap();
    let inside = mesh
        .positions
        .iter()
        .filter(|p| (p[0] - 20.0).abs() < 4.0 && p[2] > 2.0 && p[2] < 18.0)
        .map(|p| p[2])
        .fold(0.0_f64, f64::max);
    assert!(close(inside, 10.0 + r * 2.0_f64.sqrt()), "{inside}");
    // Another print direction turns the roof: how far the hole reaches along it.
    for (up, k, sign) in [("-z", 2, -1.0), ("+x", 0, 1.0), ("-x", 0, -1.0)] {
        let state = built(&mut engine, features(json!({"teardrop_up": up})));
        let body = state.bodies()[0].kernel;
        let got = BLOCK - volumes(&engine, &state)[0];
        assert!(close(got, area * 30.0), "{up}: {got}");
        let tess = collet_kernel_api::TessTol {
            linear: 0.01,
            angular: 0.1,
        };
        let mesh = engine.kernel().tessellate(body, &tess).unwrap();
        let centre = [20.0, 0.0, 10.0];
        let reach = mesh
            .positions
            .iter()
            .map(|p| std::array::from_fn::<f64, 3, _>(|i| p[i] - centre[i]))
            .filter(|p| p[0].abs() < 5.0 && p[2].abs() < 5.0)
            .map(|p| sign * p[k])
            .fold(0.0_f64, f64::max);
        assert!(close(reach, r * 2.0_f64.sqrt()), "{up}: {reach}");
    }
    // Turned, and along an edge: the block's front top edge runs along X, and `teardrop_up`
    // says which way along it.
    let edge = json!([{"edge": {"between": ["f_x1/side/e_r1", "f_x1/cap-end"]}}]);
    for (extra, k, sign) in [
        (json!({"teardrop_angle": "90 deg"}), 0, -1.0),
        (json!({"teardrop_edge": edge, "teardrop_up": "+x"}), 0, 1.0),
        (json!({"teardrop_edge": edge, "teardrop_up": "-x"}), 0, -1.0),
        // Square to the edge, the way is the positive one.
        (json!({"teardrop_edge": edge}), 0, 1.0),
        (
            json!({"teardrop_edge": edge, "teardrop_angle": "90 deg"}),
            2,
            1.0,
        ),
    ] {
        let what = extra.to_string();
        let state = built(&mut engine, features(extra));
        let body = state.bodies()[0].kernel;
        let got = BLOCK - volumes(&engine, &state)[0];
        assert!(close(got, area * 30.0), "{what}: {got}");
        let tess = collet_kernel_api::TessTol {
            linear: 0.01,
            angular: 0.1,
        };
        let mesh = engine.kernel().tessellate(body, &tess).unwrap();
        let centre = [20.0, 0.0, 10.0];
        let reach = mesh
            .positions
            .iter()
            .map(|p| std::array::from_fn::<f64, 3, _>(|i| p[i] - centre[i]))
            .filter(|p| p[0].abs() < 5.0 && p[2].abs() < 5.0)
            .map(|p| sign * p[k])
            .fold(0.0_f64, f64::max);
        assert!(close(reach, r * 2.0_f64.sqrt()), "{what}: {reach}");
    }
    // A new hole's panel fills in every default: the tip still points along Print up.
    let kinds = collet_features::builtin();
    let kind = kinds.kinds().find(|k| k.type_name() == "builtin/hole");
    let turn = kind
        .expect("the hole")
        .params()
        .into_iter()
        .find(|p| p.key == "teardrop_angle")
        .and_then(|p| match p.kind {
            ParamKind::Angle { default } => Some(default),
            _ => None,
        })
        .expect("an angle");
    let state = built(&mut engine, features(json!({"teardrop_angle": turn})));
    let body = state.bodies()[0].kernel;
    let tess = collet_kernel_api::TessTol {
        linear: 0.01,
        angular: 0.1,
    };
    let mesh = engine.kernel().tessellate(body, &tess).unwrap();
    let top = mesh
        .positions
        .iter()
        .filter(|p| (p[0] - 20.0).abs() < 4.0 && p[2] > 2.0 && p[2] < 18.0)
        .map(|p| p[2])
        .fold(0.0_f64, f64::max);
    assert!(close(top, 10.0 + r * 2.0_f64.sqrt()), "{top}");
    // Along the print direction the hole stays round.
    let state = built(&mut engine, features(json!({"teardrop_up": "+y"})));
    let got = BLOCK - volumes(&engine, &state)[0];
    assert!(close(got, cylinder(6.6, 30.0)), "{got}");
    // A vertical hole stays round, with a note.
    let state = built(&mut engine, drilled(json!({"teardrop": "yes"})));
    let got = BLOCK - volumes(&engine, &state)[0];
    assert!(close(got, cylinder(6.6, 20.0)), "{got}");
}

/// What a countersink of diameter `d` (90 degrees) takes beyond a hole of diameter `hole`.
fn sink(d: f64, hole: f64) -> f64 {
    let (big, r) = (d / 2.0, hole / 2.0);
    let h = big - r;
    PI * h / 3.0 * (big * big + big * r + r * r) - cylinder(hole, h)
}

#[test]
fn the_fit_sizes_a_clearance_hole() {
    let Some(mut engine) = engine() else {
        return;
    };
    for (hole, d) in [
        (json!({"fit": "close"}), 6.4),
        (json!({"fit": "normal"}), 6.6),
        (json!({"fit": "loose"}), 7.0),
        (json!({"size": "1/4-20", "fit": "loose"}), 0.296875 * 25.4),
        // A tapped hole is at the tap size whatever the fit.
        (json!({"kind": "tapped", "fit": "loose"}), 5.0),
    ] {
        let got = removed(&mut engine, hole.clone());
        assert!(close(got, cylinder(d, 20.0)), "{hole}: {got}");
    }
}

#[test]
fn countersinks_on_the_near_and_far_side() {
    let Some(mut engine) = engine() else {
        return;
    };
    let got = removed(
        &mut engine,
        json!({"near_sink": "10 mm", "far_sink": "9 mm"}),
    );
    let want = cylinder(6.6, 20.0) + sink(10.0, 6.6) + sink(9.0, 6.6);
    assert!(close(got, want), "{got} {want}");
    // A blind hole has no far side.
    let got = removed(
        &mut engine,
        json!({"end": "blind", "depth": "10 mm", "far_sink": "9 mm"}),
    );
    assert!(close(got, cylinder(6.6, 10.0)), "{got}");
}

#[test]
fn the_far_side_of_a_through_hole_is_past_the_last_wall() {
    let Some(mut engine) = engine() else {
        return;
    };
    // A second plate, 10 thick, with a gap of 20 under the block.
    let under = |hole: Value| {
        let mut features = drilled(hole);
        features.splice(
            2..2,
            [
                feature(
                    "f_lp",
                    "builtin/plane",
                    json!({"plane": [{"datum": "XY"}], "distance": "-30 mm"}),
                ),
                rectangle("f_ls", json!({"plane": "f_lp"}), [0.0, 0.0, 40.0, 30.0]),
                feature(
                    "f_lx",
                    "builtin/extrude",
                    json!({"profile": {"sketch": "f_ls"}, "depth": "10 mm", "operation": "new"}),
                ),
            ],
        );
        features
    };
    let plate = 40.0 * 30.0 * 10.0;
    for (end, lower) in [("through", sink(9.0, 6.6)), ("up_to_next", 0.0)] {
        let state = built(&mut engine, under(json!({"end": end, "far_sink": "9 mm"})));
        let got = volumes(&engine, &state);
        let (upper, below) = if end == "through" {
            (
                BLOCK - cylinder(6.6, 20.0),
                plate - cylinder(6.6, 10.0) - lower,
            )
        } else {
            (BLOCK - cylinder(6.6, 20.0) - sink(9.0, 6.6), plate)
        };
        assert!(close(got[0], upper), "{end}: {} {upper}", got[0]);
        assert!(close(got[1], below), "{end}: {} {below}", got[1]);
    }
}

#[test]
fn a_hole_that_points_away_from_the_part_is_refused() {
    let Some(mut engine) = engine() else {
        return;
    };
    for end in [
        json!({"flip": "yes"}),
        json!({"flip": "yes", "end": "blind", "depth": "5 mm"}),
    ] {
        let state = build(&mut engine, drilled(end));
        let Status::Error(message) = &state.features.last().unwrap().status else {
            panic!("the hole cut into the air");
        };
        assert!(message.contains("meets nothing"), "{message}");
        // Nothing is cut, not even the dimple behind the face.
        assert!(close(volumes(&engine, &state)[0], BLOCK));
    }
}
