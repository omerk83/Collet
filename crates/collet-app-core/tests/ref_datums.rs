//! Reference axes, points and coordinate systems (`builtin/axis`, `builtin/point`,
//! `builtin/csys`, ADR-0030). Each kind publishes a plane whose origin / X match the closed
//! form. A sketch on a csys follows an upstream edit (corpus `ref-datums`). Skipped without
//! OpenCASCADE unless `COLLET_REQUIRE_KERNELS` names it.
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

fn cylinder(more: Vec<Arc<Feature>>) -> Part {
    let mut part = Part::new("Cylinder", "parts/cyl");
    part.features = vec![
        feature(
            "f_sk",
            "builtin/sketch",
            json!({"plane": {"datum": "XY"}, "entities": [
                {"id": "e_c1", "circle": {"center": [0.0, 0.0], "radius": 10.0}}
            ]}),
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
        assert_eq!(f.status, Status::Built, "{}: {:?}", f.id, f.status);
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
        .expect("the feature published a plane")
}

fn near(a: [f64; 3], b: [f64; 3]) -> bool {
    (0..3).all(|i| (a[i] - b[i]).abs() < 1e-6)
}

fn on_axis(origin: [f64; 3], dir: [f64; 3], p: [f64; 3]) -> bool {
    let t = (0..3).map(|i| (p[i] - origin[i]) * dir[i]).sum::<f64>();
    near(
        [
            origin[0] + t * dir[0],
            origin[1] + t * dir[1],
            origin[2] + t * dir[2],
        ],
        p,
    )
}

fn side(a: &str) -> String {
    format!("f_x1/side/{a}")
}

fn corner(a: &str, b: &str) -> Value {
    json!({"vertex": {"of": [side(a), side(b), "f_x1/cap-end"]}})
}

#[test]
fn two_planes_two_points_and_an_edge_make_axes() {
    let Some(mut engine) = engine() else {
        return;
    };
    let part = block(vec![
        feature(
            "f_ax1",
            "builtin/axis",
            json!({"kind": "planes", "plane": [{"datum": "XZ"}, {"datum": "XY"}]}),
        ),
        feature(
            "f_ax2",
            "builtin/axis",
            json!({"kind": "points", "points": [corner("e_a1", "e_a4"), corner("e_a2", "e_a3")]}),
        ),
        feature(
            "f_ax3",
            "builtin/axis",
            json!({"kind": "edge", "edge": [{"edge": {"between": [side("e_a1"), "f_x1/cap-end"]}}]}),
        ),
    ]);
    let state = rebuild(&mut engine, &part);
    let a1 = plane_of(&state, "f_ax1");
    assert!(near(a1.x, [1.0, 0.0, 0.0]), "{:?}", a1.x);
    assert!(on_axis(a1.origin, a1.x, [0.0, 0.0, 0.0]), "{:?}", a1.origin);
    let a2 = plane_of(&state, "f_ax2");
    let len = (40.0f64.hypot(30.0)).max(1e-12);
    assert!(near(a2.x, [40.0 / len, 30.0 / len, 0.0]), "{:?}", a2.x);
    assert!(on_axis(a2.origin, a2.x, [0.0, 0.0, 20.0]));
    assert!(on_axis(a2.origin, a2.x, [40.0, 30.0, 20.0]));
    let a3 = plane_of(&state, "f_ax3");
    assert!(near(a3.x, [1.0, 0.0, 0.0]), "{:?}", a3.x);
    assert!(on_axis(a3.origin, a3.x, [0.0, 0.0, 20.0]));
}

#[test]
fn a_cylinder_face_gives_its_axis() {
    let Some(mut engine) = engine() else {
        return;
    };
    let part = cylinder(vec![feature(
        "f_ax1",
        "builtin/axis",
        json!({"kind": "cylinder", "faces": [{"face": "f_x1/side/e_c1"}]}),
    )]);
    let a = plane_of(&rebuild(&mut engine, &part), "f_ax1");
    assert!(near(a.x, [0.0, 0.0, 1.0]), "{:?}", a.x);
    assert!(
        a.origin[0].abs() < 1e-6 && a.origin[1].abs() < 1e-6,
        "{:?}",
        a.origin
    );
}

#[test]
fn points_sit_where_the_closed_form_says() {
    let Some(mut engine) = engine() else {
        return;
    };
    let part = block(vec![
        feature(
            "f_p1",
            "builtin/point",
            json!({"kind": "vertex", "points": [corner("e_a2", "e_a3")]}),
        ),
        feature(
            "f_p2",
            "builtin/point",
            json!({"kind": "face_centre", "faces": [{"face": "f_x1/cap-end"}]}),
        ),
        feature(
            "f_p3",
            "builtin/point",
            json!({"kind": "on_edge", "edge": [{"edge": {"between": [side("e_a1"), "f_x1/cap-end"]}}],
                   "distance": "10 mm"}),
        ),
    ]);
    let state = rebuild(&mut engine, &part);
    assert!(near(plane_of(&state, "f_p1").origin, [40.0, 30.0, 20.0]));
    assert!(near(plane_of(&state, "f_p2").origin, [20.0, 15.0, 20.0]));
    assert!(near(plane_of(&state, "f_p3").origin, [10.0, 0.0, 20.0]));
}

#[test]
fn arc_centre_is_the_circle_centre() {
    let Some(mut engine) = engine() else {
        return;
    };
    let part = cylinder(vec![feature(
        "f_p1",
        "builtin/point",
        json!({"kind": "arc_centre", "edge": [{"edge": {"between": ["f_x1/side/e_c1", "f_x1/cap-end"]}}]}),
    )]);
    let p = plane_of(&rebuild(&mut engine, &part), "f_p1");
    assert!(near(p.origin, [0.0, 0.0, 20.0]), "{:?}", p.origin);
}

#[test]
fn a_csys_on_the_top_face_carries_a_sketch() {
    let Some(mut engine) = engine() else {
        return;
    };
    let part = block(vec![
        feature(
            "f_cs",
            "builtin/csys",
            json!({"kind": "plane", "plane": [{"face": "f_x1/cap-end"}]}),
        ),
        feature(
            "f_s2",
            "builtin/sketch",
            json!({"plane": {"plane": "f_cs"},
                   "entities": [{"id": "e_c1", "circle": {"center": [20.0, 15.0], "radius": 5.0}}]}),
        ),
        feature(
            "f_x2",
            "builtin/extrude",
            json!({"profile": {"sketch": "f_s2"}, "depth": "2 mm",
                   "direction": "reverse", "operation": "cut"}),
        ),
    ]);
    let state = rebuild(&mut engine, &part);
    let cs = plane_of(&state, "f_cs");
    assert!((cs.origin[2] - 20.0).abs() < 1e-6, "{:?}", cs.origin);
    assert!(near(cs.normal, [0.0, 0.0, 1.0]) || near(cs.normal, [0.0, 0.0, -1.0]));
    let body = state.bodies()[0].kernel;
    let mass = engine.kernel().mass_properties(body).unwrap();
    let expected = 24000.0 - PI * 25.0 * 2.0;
    assert!(
        (mass.volume - expected).abs() < 1e-4,
        "{} vs {expected}",
        mass.volume
    );
}

#[test]
fn origin_csys_takes_x_from_the_edge() {
    let Some(mut engine) = engine() else {
        return;
    };
    let part = block(vec![feature(
        "f_cs",
        "builtin/csys",
        json!({"kind": "origin", "points": [corner("e_a1", "e_a4")],
               "edge": [{"edge": {"between": [side("e_a1"), "f_x1/cap-end"]}}]}),
    )]);
    let p = plane_of(&rebuild(&mut engine, &part), "f_cs");
    assert!(near(p.origin, [0.0, 0.0, 20.0]), "{:?}", p.origin);
    assert!(near(p.x, [1.0, 0.0, 0.0]), "{:?}", p.x);
}

#[test]
fn a_wrong_definition_is_refused() {
    let kinds = collet_features::builtin();
    let check = |ty: &str, definition: Value| {
        let Value::Object(d) = definition else {
            unreachable!()
        };
        kinds.get(&FeatureType(ty.to_owned())).unwrap().check(d)
    };
    assert!(
        check(
            "builtin/axis",
            json!({"kind": "planes", "plane": [{"datum": "XY"}]})
        )
        .is_err()
    );
    assert!(check("builtin/point", json!({"kind": "vertex", "points": []})).is_err());
    assert!(check("builtin/csys", json!({"kind": "plane"})).is_err());
    assert!(
        check(
            "builtin/axis",
            json!({"kind": "planes", "plane": [{"datum": "XY"}, {"datum": "XZ"}]})
        )
        .is_ok()
    );
}

#[test]
fn parallel_planes_do_not_make_an_axis() {
    let Some(mut engine) = engine() else {
        return;
    };
    let part = block(vec![feature(
        "f_ax1",
        "builtin/axis",
        json!({"kind": "planes", "plane": [{"datum": "XY"}, {"face": "f_x1/cap-end"}]}),
    )]);
    let state = engine
        .rebuild(&Project::new("Test"), &part, &Options::default())
        .unwrap();
    assert!(
        matches!(&state.features[2].status, Status::Error(m) if m.contains("parallel")),
        "{:?}",
        state.features[2].status
    );
}
