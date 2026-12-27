//! A feature written as a script, run by the rebuild engine on a real kernel and checked
//! against closed forms. Skipped without OpenCASCADE unless `COLLET_REQUIRE_KERNELS` names it.
#![allow(clippy::unwrap_used)]

use std::f64::consts::PI;
use std::sync::Arc;

use collet_core::FeatureId;
use collet_doc::{Feature, FeatureType, Object, Part, Project};
use collet_rebuild::{Engine, FeatureKind, Options, PartState, Status};
use collet_script::{Limits, Script};
use serde_json::{Value, json};

// The two worked examples of docs/writing-tools.md, so the guide cannot teach a script that
// does not work.
const COUNTERBORE: &str = include_str!("../../../docs/tool-examples/counterbore.ts");
const HEX_NUT_POCKET: &str = include_str!("../../../docs/tool-examples/hex-nut-pocket.ts");

fn fid(id: &str) -> FeatureId {
    FeatureId::parse(id).unwrap()
}

fn feature(id: &str, kind: &str, definition: Value) -> Arc<Feature> {
    let Value::Object(definition) = definition else {
        panic!("object")
    };
    let mut f = Feature::new(FeatureType(kind.to_owned()), id, definition);
    f.id = fid(id);
    Arc::new(f)
}

/// A 40 × 40 × 20 block centred on the Z axis, and the scripted counterbore in its top face.
fn part(counterbore: &Script, edit: impl FnOnce(&mut Object)) -> Part {
    let corners = [[-20.0, -20.0], [20.0, -20.0], [20.0, 20.0], [-20.0, 20.0]];
    let sides: Vec<Value> = (0..4)
        .map(|i| json!({"id": format!("e_b{}", i + 1), "line": {"from": corners[i], "to": corners[(i + 1) % 4]}}))
        .collect();
    let mut definition = json!({"face": [{"face": "f_pad/cap-end"}]})
        .as_object()
        .unwrap()
        .clone();
    edit(&mut definition);
    let mut part = Part::new("Block", "parts/block");
    part.features = vec![
        feature(
            "f_sk",
            "builtin/sketch",
            json!({"plane": {"datum": "XY"}, "entities": sides}),
        ),
        feature(
            "f_pad",
            "builtin/extrude",
            json!({"profile": {"sketch": "f_sk"}, "depth": "20 mm"}),
        ),
        feature("f_cb", counterbore.type_name(), Value::Object(definition)),
    ];
    part
}

fn engine(script: Script) -> Option<Engine> {
    let Some(kernel) = collet_kernel_occt::open() else {
        let required = std::env::var("COLLET_REQUIRE_KERNELS").unwrap_or_default();
        assert!(
            !required.split(',').any(|k| k.trim() == "occt"),
            "COLLET_REQUIRE_KERNELS names occt, but this build does not have it"
        );
        eprintln!("skipped: this build has no OpenCASCADE kernel (see docs/building.md)");
        return None;
    };
    let kinds = collet_features::builtin().with(Arc::new(script));
    Some(Engine::new(kernel, Arc::new(kinds)))
}

fn volumes(engine: &Engine, state: &PartState) -> Vec<f64> {
    state
        .bodies()
        .iter()
        .map(|b| engine.kernel().mass_properties(b.kernel).unwrap().volume)
        .collect()
}

fn script() -> Script {
    Script::load("test", "counterbore.ts", COUNTERBORE, Limits::default()).unwrap()
}

fn rebuild(engine: &mut Engine, part: &Part) -> PartState {
    let project = Project::new("Test");
    let state = engine.rebuild(&project, part, &Options::default()).unwrap();
    for f in &state.features {
        assert_eq!(f.status, Status::Built, "{}", f.id);
    }
    state
}

fn closed_form(hole: f64, bore: f64, bore_depth: f64) -> f64 {
    let (r, big) = (hole / 2.0, bore / 2.0);
    40.0 * 40.0 * 20.0 - PI * big * big * bore_depth - PI * r * r * (20.0 - bore_depth)
}

#[test]
fn a_counterbore_script_matches_the_closed_form_and_follows_its_parameters() {
    let cb = script();
    let Some(mut engine) = engine(cb.clone()) else {
        return;
    };
    let state = rebuild(&mut engine, &part(&cb, |_| {}));
    let v = volumes(&engine, &state);
    assert_eq!(v.len(), 1);
    assert!(
        (v[0] - closed_form(6.0, 10.0, 4.0)).abs() < 1e-6,
        "{} vs {}",
        v[0],
        closed_form(6.0, 10.0, 4.0)
    );

    // Edit the parameters by hand: the feature rebuilds, nothing else changes.
    let edited = part(&cb, |d| {
        d.insert("hole".into(), json!("8 mm"));
        d.insert("boreDepth".into(), json!("5 mm"));
    });
    let state = rebuild(&mut engine, &edited);
    let v = volumes(&engine, &state);
    assert!(
        (v[0] - closed_form(8.0, 10.0, 5.0)).abs() < 1e-6,
        "{}",
        v[0]
    );
}

#[test]
fn building_twice_gives_identical_geometry() {
    let cb = script();
    let measure = || {
        let mut engine = engine(cb.clone())?;
        let state = rebuild(&mut engine, &part(&cb, |_| {}));
        let body = &state.bodies()[0];
        let mass = engine.kernel().mass_properties(body.kernel).unwrap();
        let names: Vec<String> = format!("{:?}", body.names)
            .lines()
            .map(str::to_owned)
            .collect();
        Some((
            mass.volume.to_bits(),
            mass.area.to_bits(),
            mass.centroid.map(f64::to_bits),
            names,
        ))
    };
    let (Some(a), Some(b)) = (measure(), measure()) else {
        return;
    };
    assert_eq!(a, b);
}

#[test]
fn a_limit_or_an_error_in_the_script_fails_that_feature_only() {
    let cb = script();
    let Some(mut engine) = engine(cb.clone()) else {
        return;
    };
    let project = Project::new("Test");
    // A hole smaller than the script's own minimum.
    let bad = part(&cb, |d| {
        d.insert("hole".into(), json!("0.1 mm"));
    });
    let state = engine.rebuild(&project, &bad, &Options::default()).unwrap();
    assert_eq!(state.features[1].status, Status::Built);
    let Status::Error(message) = &state.features[2].status else {
        panic!("{:?}", state.features[2].status)
    };
    assert!(message.contains("minimum"), "{message}");
    // The block is still there.
    assert_eq!(state.bodies().len(), 1);
}

#[test]
fn the_hex_nut_pocket_example_matches_the_closed_form() {
    let pocket = Script::load(
        "test",
        "hex-nut-pocket.ts",
        HEX_NUT_POCKET,
        Limits::default(),
    )
    .unwrap();
    let Some(mut engine) = engine(pocket.clone()) else {
        return;
    };
    // Area of a regular hexagon of width `w` across flats: (sqrt 3 / 2) w².
    let expected =
        |flats: f64, depth: f64| 40.0 * 40.0 * 20.0 - 3f64.sqrt() / 2.0 * flats * flats * depth;
    let state = rebuild(&mut engine, &part(&pocket, |_| {}));
    let v = volumes(&engine, &state);
    assert!((v[0] - expected(13.4, 6.5)).abs() < 1e-6, "{}", v[0]);

    // Turning the hexagon does not change the volume; the width and depth do.
    let edited = part(&pocket, |d| {
        d.insert("rotation".into(), json!("30 deg"));
        d.insert("acrossFlats".into(), json!("10 mm"));
        d.insert("depth".into(), json!("8 mm"));
    });
    let state = rebuild(&mut engine, &edited);
    let v = volumes(&engine, &state);
    assert!((v[0] - expected(10.4, 8.0)).abs() < 1e-6, "{}", v[0]);
}

/// A script with one face list and one angle, drafting the faces about the XY plane.
const DRAFT: &str = r#"import { angle, defineFeature, select } from "collet";
export default defineFeature({
  id: "draft-sides",
  params: { faces: select.face({ label: "Faces" }), angle: angle({ default: "3 deg" }) },
  build(ctx, p) { ctx.draft(p.faces, ctx.planeXY(), p.angle.rad); },
});
"#;

/// Rounds the vertical edges by two radii, or bevels three top edges each by its own size.
/// Handles of a body are spent once the body is changed, so each is its own feature.
const SIZES: &str = r#"import { defineFeature, enumOf, select } from "collet";
export default defineFeature({
  id: "sized-edges",
  params: {
    what: enumOf(["fillet", "chamfer"]),
    edges: select.edge({ label: "Edges" }),
  },
  build(ctx, p) {
    if (p.what === "fillet") {
      ctx.filletEach(p.edges.map((e, i) => [e, i % 2 === 0 ? 1 : 2]));
    } else {
      ctx.chamferEach([
        [p.edges[0], { distance: 1 }],
        [p.edges[1], { distance: 1, distance2: 2 }],
        [p.edges[2], { distance: 2, angle: Math.PI / 4 }],
      ]);
    }
  },
});
"#;

fn block_with(script: &Script, definition: Value) -> Part {
    let corners = [[-20.0, -20.0], [20.0, -20.0], [20.0, 20.0], [-20.0, 20.0]];
    let sides: Vec<Value> = (0..4)
        .map(|i| json!({"id": format!("e_b{}", i + 1), "line": {"from": corners[i], "to": corners[(i + 1) % 4]}}))
        .collect();
    let mut part = Part::new("Block", "parts/block");
    part.features = vec![
        feature(
            "f_sk",
            "builtin/sketch",
            json!({"plane": {"datum": "XY"}, "entities": sides}),
        ),
        feature(
            "f_pad",
            "builtin/extrude",
            json!({"profile": {"sketch": "f_sk"}, "depth": "20 mm"}),
        ),
        feature("f_x", script.type_name(), definition),
    ];
    part
}

#[test]
fn a_script_drafts_faces_and_the_volume_matches_the_closed_form() {
    let draft = Script::load("test", "draft.ts", DRAFT, Limits::default()).unwrap();
    let Some(mut engine) = engine(draft.clone()) else {
        return;
    };
    let faces: Vec<Value> = (1..=4)
        .map(|i| json!({"face": format!("f_pad/side/e_b{i}")}))
        .collect();
    let state = rebuild(&mut engine, &block_with(&draft, json!({"faces": faces})));
    // Each side moves in by z·tan 3° at height z: (40 − 2zt)² from 0 to 20.
    let (t, h) = (3f64.to_radians().tan(), 20.0);
    let expected = 1600.0 * h - 80.0 * t * h * h + 4.0 * t * t * h * h * h / 3.0;
    let v = volumes(&engine, &state);
    assert!((v[0] - expected).abs() < 1e-6, "{} vs {expected}", v[0]);
    // The drafted faces keep their names, so a later reference still finds them.
    let names = format!("{:?}", state.bodies()[0].names);
    assert!(names.contains("e_b3"), "{names}");
}

#[test]
fn a_script_sizes_each_edge_on_its_own() {
    let sized = Script::load("test", "sizes.ts", SIZES, Limits::default()).unwrap();
    let Some(mut engine) = engine(sized.clone()) else {
        return;
    };
    let edge = |a: usize, b: &str| json!({"edge": {"between": [format!("f_pad/side/e_b{a}"), b]}});
    let count = |engine: &Engine, state: &PartState| {
        let body = state.bodies()[0].kernel;
        engine.kernel().topology(body).unwrap().faces.len()
    };

    // The four vertical edges, radii 1, 2, 1, 2: each corner loses (1 − π/4) r² along 20 mm.
    let up: Vec<Value> = (1..=4)
        .map(|i| edge(i, &format!("f_pad/side/e_b{}", i % 4 + 1)))
        .collect();
    let state = rebuild(
        &mut engine,
        &block_with(&sized, json!({"what": "fillet", "edges": up})),
    );
    let expected = 32000.0 - 20.0 * (1.0 - PI / 4.0) * (1.0 + 4.0 + 1.0 + 4.0);
    let v = volumes(&engine, &state)[0];
    assert!((v - expected).abs() < 1e-6, "{v} vs {expected}");
    assert_eq!(count(&engine, &state), 6 + 4);

    // Three 40 mm edges that share no corner: 1 mm, 1 by 2 mm, and 2 mm at 45° each cut off a
    // right triangle (legs 1·1, 1·2, 2·2).
    let edges = vec![
        edge(1, "f_pad/cap-end"),
        edge(3, "f_pad/cap-end"),
        edge(2, "f_pad/cap-start"),
    ];
    let state = rebuild(
        &mut engine,
        &block_with(&sized, json!({"what": "chamfer", "edges": edges})),
    );
    let expected = 32000.0 - 40.0 * (0.5 * 1.0 + 0.5 * 2.0 + 0.5 * 4.0);
    let v = volumes(&engine, &state)[0];
    assert!((v - expected).abs() < 1e-6, "{v} vs {expected}");
    assert_eq!(count(&engine, &state), 6 + 3);
}
