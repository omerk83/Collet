//! A plain parameter takes the project's unit in the field that uses it.
//!
//! Needs OpenCASCADE for the volume checks. Skipped without it unless
//! `COLLET_REQUIRE_KERNELS` names it.
#![allow(clippy::unwrap_used)]

use std::f64::consts::PI;
use std::sync::Arc;

use collet_core::{FeatureId, Unit};
use collet_doc::{Feature, FeatureType, Parameter, Part, Project};
use collet_rebuild::{Engine, Options, PartState, Status};
use serde_json::{Value, json};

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

fn rectangle(prefix: &str, points: &[[f64; 2]]) -> Vec<Value> {
    (0..points.len())
        .map(|i| {
            json!({"id": format!("e_{prefix}{}", i + 1),
                   "line": {"from": points[i], "to": points[(i + 1) % points.len()]}})
        })
        .collect()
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

fn rebuild(engine: &mut Engine, project: &Project, part: &Part) -> PartState {
    engine.rebuild(project, part, &Options::default()).unwrap()
}

fn volume(engine: &Engine, state: &PartState) -> f64 {
    let bodies = state.bodies();
    assert_eq!(bodies.len(), 1);
    engine
        .kernel()
        .mass_properties(bodies[0].kernel)
        .unwrap()
        .volume
}

fn plate(depth: &str, width_expr: &str) -> Part {
    let mut part = Part::new("Plate", "parts/plate");
    part.parameters = vec![Parameter::new("width", width_expr)];
    part.features = vec![
        feature(
            "f_sk",
            "builtin/sketch",
            json!({"plane": {"datum": "XY"}, "entities": rectangle("a", &[
                [0.0, 0.0], [40.0, 0.0], [40.0, 20.0], [0.0, 20.0],
            ])}),
        ),
        feature(
            "f_pad",
            "builtin/extrude",
            json!({"profile": {"sketch": "f_sk"}, "depth": depth}),
        ),
    ];
    part
}

fn close(actual: f64, expected: f64) {
    assert!(
        (actual - expected).abs() <= 1e-6 * expected.abs().max(1.0),
        "{actual} is not {expected}"
    );
}

#[test]
fn a_plain_length_parameter_uses_the_project_unit() {
    let Some(mut engine) = engine() else {
        return;
    };
    let mut project = Project::new("Units");
    project.units.length = Unit::In;
    let inches = rebuild(&mut engine, &project, &plate("width", "2"));
    // 40 mm by 20 mm by 2 inches.
    close(volume(&engine, &inches), 40.0 * 20.0 * 50.8);

    project.units.length = Unit::Mm;
    let millimetres = rebuild(&mut engine, &project, &plate("width", "2"));
    close(volume(&engine, &millimetres), 40.0 * 20.0 * 2.0);

    let explicit = rebuild(&mut engine, &project, &plate("width", "2 in"));
    close(volume(&engine, &explicit), 40.0 * 20.0 * 50.8);
}

#[test]
fn a_plain_angle_parameter_uses_the_project_angle_unit() {
    let Some(mut engine) = engine() else {
        return;
    };
    let mut entities = rectangle("r", &[[10.0, 0.0], [20.0, 0.0], [20.0, 10.0], [10.0, 10.0]]);
    entities.push(json!({"id": "e_c1", "line": {"from": [0.0, 0.0], "to": [0.0, 10.0]}, "construction": true}));
    let mut part = Part::new("Turn", "parts/turn");
    part.parameters = vec![Parameter::new("a", "30")];
    part.features = vec![
        feature(
            "f_sk",
            "builtin/sketch",
            json!({"plane": {"datum": "XY"}, "entities": entities}),
        ),
        feature(
            "f_rev",
            "builtin/revolve",
            json!({"profile": {"sketch": "f_sk"}, "axis": {"line": "e_c1"}, "angle": "a"}),
        ),
    ];

    // Degrees, the default: 30 degrees of the shell between radius 10 and 20.
    let mut project = Project::new("Degrees");
    let turned = rebuild(&mut engine, &project, &part);
    assert!(turned.features.iter().all(|f| f.status == Status::Built));
    let full = PI * (400.0 - 100.0) * 10.0;
    close(volume(&engine, &turned), full * 30.0 / 360.0);

    // Radians: a plain 30 is 30 rad, which is more than a full turn, so the feature
    // refuses it. It is not read as 30 degrees.
    project.units.angle = Unit::Rad;
    let refused = rebuild(&mut engine, &project, &part);
    match &refused.features[1].status {
        Status::Error(message) => assert!(
            message.contains("1718"),
            "30 rad should be reported in degrees, got {message}"
        ),
        other => panic!("expected the revolve to refuse 30 rad, got {other:?}"),
    }

    // One radian of the same shell: pi*(20^2-10^2)*10 * (1 / 2pi) = 1500.
    part.parameters[0].expr = "1".to_owned();
    let one = rebuild(&mut engine, &project, &part);
    assert!(one.features.iter().all(|f| f.status == Status::Built));
    close(volume(&engine, &one), 1500.0);
}
