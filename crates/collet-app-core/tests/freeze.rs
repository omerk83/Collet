//! The freeze bar (ADR-0046): frozen features keep the parameter values of the moment they were
//! frozen, no command changes them, and the bar survives saving.
//!
//! Extrudes only, so any kernel will do.
#![allow(clippy::unwrap_used)]

use collet_app_core::Session;
use collet_commands::Actor;
use serde_json::{Value, json};

fn run(session: &mut Session, command: &str, params: Value) -> Value {
    session
        .run(Actor::Cli, command, params)
        .unwrap_or_else(|e| panic!("{command}: {e}"))
}

fn refused(session: &mut Session, command: &str, params: Value) {
    let before = session.bus().digest().to_owned();
    let error = session.run(Actor::Cli, command, params).expect_err(command);
    assert!(error.to_string().contains("frozen"), "{command}: {error}");
    assert_eq!(session.bus().digest(), before, "{command}");
}

/// Checks the volume of each body of the only part.
fn check_volumes(session: &mut Session, wanted: [f64; 2]) {
    let report = session.rebuild();
    let got: Vec<f64> = report["parts"][0]["bodies"]
        .as_array()
        .unwrap()
        .iter()
        .map(|body| body["volume"].as_f64().unwrap())
        .collect();
    let near = |(a, b): (&f64, &f64)| (a - b).abs() < 1e-6;
    assert!(
        got.len() == 2 && got.iter().zip(&wanted).all(near),
        "{got:?}"
    );
}

#[test]
fn a_frozen_feature_keeps_its_values_and_cannot_be_changed() {
    let dir = std::env::temp_dir().join(format!("collet-freeze-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut session = Session::create(&dir, "Freeze").unwrap();
    let part = run(&mut session, "part.create", json!({"name": "Block"}))["id"].clone();
    run(
        &mut session,
        "parameter.set",
        json!({"name": "h", "expr": "10 mm"}),
    );
    let mut features = Vec::new();
    for x in [0.0, 20.0] {
        let sketch = run(
            &mut session,
            "feature.create",
            json!({"part": part, "type": "builtin/sketch",
                   "definition": {"plane": {"datum": "XY"}, "entities": [
                       {"id": "e_1", "line": {"from": [x, 0], "to": [x + 10.0, 0]}},
                       {"id": "e_2", "line": {"from": [x + 10.0, 0], "to": [x + 10.0, 10]}},
                       {"id": "e_3", "line": {"from": [x + 10.0, 10], "to": [x, 10]}},
                       {"id": "e_4", "line": {"from": [x, 10], "to": [x, 0]}}]}}),
        )["id"]
            .clone();
        let extrude = run(
            &mut session,
            "feature.create",
            json!({"part": part, "type": "builtin/extrude",
                   "definition": {"profile": {"sketch": sketch}, "depth": "h",
                                  "operation": "new"}}),
        )["id"]
            .clone();
        features.push((sketch, extrude));
    }
    let (first_sketch, first) = features[0].clone();
    run(
        &mut session,
        "freeze.set",
        json!({"part": part, "through": first}),
    );

    // A parameter change moves the second block only.
    run(
        &mut session,
        "parameter.set",
        json!({"name": "h", "expr": "30 mm"}),
    );
    check_volumes(&mut session, [1000.0, 3000.0]);

    refused(
        &mut session,
        "feature.delete",
        json!({"part": part, "id": first}),
    );
    refused(
        &mut session,
        "feature.suppress",
        json!({"part": part, "id": first, "suppressed": true}),
    );
    refused(
        &mut session,
        "feature.reorder",
        json!({"part": part, "id": features[1].0, "before": first_sketch}),
    );
    refused(
        &mut session,
        "feature.edit",
        json!({"part": part, "id": first,
               "definition": {"profile": {"sketch": first_sketch}, "depth": "5 mm",
                              "operation": "new"}}),
    );
    // Below the bar and the name of a frozen feature are free.
    run(
        &mut session,
        "feature.rename",
        json!({"part": part, "id": first, "name": "Base"}),
    );
    run(
        &mut session,
        "feature.suppress",
        json!({"part": part, "id": features[1].1, "suppressed": true}),
    );
    session.undo().unwrap();

    // Saved and opened again, the frozen block is built with the saved values.
    session.save().unwrap();
    drop(session);
    let mut session = Session::open(&dir).unwrap();
    check_volumes(&mut session, [1000.0, 3000.0]);

    run(&mut session, "freeze.set", json!({"part": part}));
    check_volumes(&mut session, [3000.0, 3000.0]);
    let _ = std::fs::remove_dir_all(&dir);
}
