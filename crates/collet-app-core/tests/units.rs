//! Changing the units of a part that has features: nothing changes size (issue 647).
#![allow(clippy::unwrap_used)]

use collet_app_core::{KernelChoice, Session};
use collet_commands::Actor;
use collet_doc::units::{ANGLE_KEYS, LENGTH_KEYS};
use collet_rebuild::ParamKind;
use serde_json::{Value, json};

fn session(name: &str) -> Session {
    let dir = std::env::temp_dir().join(format!("collet-units-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let mut session = Session::create(&dir, "Test").unwrap();
    session.use_kernel(KernelChoice::Mock).unwrap();
    session
}

fn run(session: &mut Session, command: &str, params: Value) -> Value {
    session
        .run(Actor::Cli, command, params)
        .unwrap_or_else(|e| panic!("{command}: {e}"))
}

fn volume(session: &mut Session) -> f64 {
    let report = session.rebuild()["parts"][0].clone();
    for feature in report["features"].as_array().unwrap() {
        assert_eq!(feature["status"], "built", "{feature}");
    }
    report["bodies"][0]["volume"].as_f64().unwrap()
}

/// A plate drawn and extruded with plain numbers, a parameter and an equation.
fn plate(session: &mut Session) -> (Value, Value, Value) {
    let part = run(session, "part.create", json!({"name": "Plate"}))["id"].clone();
    run(
        session,
        "parameter.set",
        json!({"part": part, "name": "w", "expr": "40"}),
    );
    let sketch = run(
        session,
        "feature.create",
        json!({"part": part, "type": "builtin/sketch",
               "definition": {"plane": {"datum": "XY"}}}),
    )["id"]
        .clone();
    run(
        session,
        "sketch.add",
        json!({"part": part, "sketch": sketch,
        "entities": [
            {"id": "e_b", "line": {"from": [0, 0], "to": [40, 0]}},
            {"id": "e_r", "line": {"from": [40, 0], "to": [40, 20]}},
            {"id": "e_t", "line": {"from": [40, 20], "to": [0, 20]}},
            {"id": "e_l", "line": {"from": [0, 20], "to": [0, 0]}}
        ],
        "constraints": [
            {"id": "c_1", "coincident": ["e_b.end", "e_r.start"]},
            {"id": "c_2", "coincident": ["e_r.end", "e_t.start"]},
            {"id": "c_3", "coincident": ["e_t.end", "e_l.start"]},
            {"id": "c_4", "coincident": ["e_l.end", "e_b.start"]},
            {"id": "c_5", "horizontal": ["e_b"]},
            {"id": "c_6", "horizontal": ["e_t"]},
            {"id": "c_7", "vertical": ["e_r"]},
            {"id": "c_8", "vertical": ["e_l"]},
            {"id": "c_9", "coincident": ["e_b.start", "origin"]}
        ],
        "dimensions": [
            {"id": "c_w", "distance": {"of": ["e_b"]}, "value": "w"},
            {"id": "c_h", "distance": {"of": ["e_r"]}, "value": "D1 - 20"}
        ]}),
    );
    let extrude = run(
        session,
        "feature.create",
        json!({"part": part, "type": "builtin/extrude",
               "definition": {"profile": {"sketch": sketch}, "depth": "w / 4"}}),
    )["id"]
        .clone();
    (part, sketch, extrude)
}

fn definition(session: &mut Session, part: &Value, id: &Value) -> Value {
    run(session, "feature.get", json!({"part": part, "id": id}))["definition"].clone()
}

#[test]
fn a_part_keeps_its_size_in_other_units() {
    let mut s = session("size");
    let (part, sketch, extrude) = plate(&mut s);
    let millimetres = volume(&mut s);
    assert!(
        (millimetres - 40.0 * 20.0 * 10.0).abs() < 1e-6,
        "{millimetres}"
    );

    run(&mut s, "project.set_units", json!({"length": "in"}));
    assert_eq!(volume(&mut s).to_bits(), millimetres.to_bits());
    assert_eq!(definition(&mut s, &part, &extrude)["depth"], "w / 4 * 1 mm");
    let stored = definition(&mut s, &part, &sketch);
    assert_eq!(stored["dimensions"][0]["value"], "w * 1 mm");
    // The plain 20 of the sum was 20 mm; the geometry is in millimetres whatever the units.
    assert_eq!(stored["dimensions"][1]["value"], "D1 - 20 mm");
    assert_eq!(stored["entities"][0]["line"]["to"], json!([40, 0]));

    run(&mut s, "project.set_units", json!({"length": "mm"}));
    assert_eq!(volume(&mut s).to_bits(), millimetres.to_bits());
    s.undo().unwrap();
    s.undo().unwrap();
    assert_eq!(definition(&mut s, &part, &extrude)["depth"], "w / 4");
}

#[test]
fn a_typed_number_says_its_old_unit_and_configurations_follow() {
    let mut s = session("configurations");
    let (part, sketch, extrude) = plate(&mut s);
    run(
        &mut s,
        "feature.edit",
        json!({"part": part, "id": extrude, "definition": {"profile": {"sketch": sketch}, "depth": "10"}}),
    );
    let thick_id = run(
        &mut s,
        "configuration.create",
        json!({"part": part, "name": "Thick"}),
    )["id"]
        .clone();
    run(
        &mut s,
        "feature.edit",
        json!({"part": part, "id": extrude, "set": {"depth": "30"},
               "configuration": thick_id}),
    );
    run(&mut s, "project.set_units", json!({"length": "in"}));
    assert_eq!(definition(&mut s, &part, &extrude)["depth"], "10 mm");
    run(
        &mut s,
        "configuration.activate",
        json!({"part": part, "id": thick_id}),
    );
    let thick = volume(&mut s);
    assert!((thick - 40.0 * 20.0 * 30.0).abs() < 1e-6, "{thick}");
}

/// Every length and angle input of a built-in feature is one the conversion knows.
#[test]
fn every_length_and_angle_input_is_converted() {
    for kind in collet_features::builtin().kinds() {
        for param in kind.params() {
            let keys: &[&str] = match param.kind {
                ParamKind::Length { .. } => &LENGTH_KEYS,
                ParamKind::Angle { .. } => &ANGLE_KEYS,
                _ => continue,
            };
            assert!(
                keys.contains(&param.key.as_str()),
                "{} `{}`",
                kind.type_name(),
                param.key
            );
        }
    }
}
