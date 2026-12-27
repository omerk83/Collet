//! A feature cannot use a later one, by any command (#660).
#![allow(clippy::unwrap_used)]

use std::sync::Arc;

use collet_commands::{Actor, Bus, Registry, Snapshot};
use collet_doc::Project;
use serde_json::{Value, json};

fn bus() -> Bus {
    Bus::new(
        Arc::new(Registry::builtin()),
        Snapshot::new(Project::new("T")),
    )
    .unwrap()
}

fn run(bus: &mut Bus, command: &str, params: Value) -> Value {
    bus.run(Actor::User, command, params)
        .unwrap_or_else(|e| panic!("{command}: {e}"))
}

fn refused(bus: &mut Bus, command: &str, params: Value) -> String {
    let before = bus.digest().to_owned();
    let error = bus.run(Actor::User, command, params).expect_err(command);
    assert_eq!(bus.digest(), before, "{command} changed something");
    error.to_string()
}

#[test]
fn a_sketch_cannot_reference_what_comes_after_it() {
    let mut bus = bus();
    let part = run(&mut bus, "part.create", json!({"name": "Plate"}))["id"].clone();
    let sketch = |bus: &mut Bus| {
        run(
            bus,
            "feature.create",
            json!({"part": part, "type": "builtin/sketch", "definition": {
                "plane": {"datum": "XY"},
                "entities": [{"id": "e_a", "line": {"from": [0, 0], "to": [30, 0]}}]
            }}),
        )["id"]
            .clone()
    };
    let first = sketch(&mut bus);
    let extrude = run(
        &mut bus,
        "feature.create",
        json!({"part": part, "type": "builtin/extrude",
               "definition": {"profile": {"sketch": first}, "depth": 3}}),
    )["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let second = sketch(&mut bus);
    let edge = json!({"edge": {"between": [
        format!("{extrude}/cap-end"), format!("{extrude}/side/e_a")
    ]}});

    let message = refused(
        &mut bus,
        "sketch.add_reference",
        json!({"part": part, "sketch": first, "of": edge, "kind": "line"}),
    );
    assert!(message.contains("comes after it"), "{message}");

    // The same through the general commands, as an agent or a script would.
    let message = refused(
        &mut bus,
        "feature.edit",
        json!({"part": part, "id": first, "set": {"plane": {"face": format!("{extrude}/cap-end")}}}),
    );
    assert!(message.contains("comes after it"), "{message}");
    let message = refused(
        &mut bus,
        "feature.create",
        json!({"part": part, "type": "builtin/sketch", "before": extrude, "definition": {
            "plane": {"face": format!("{extrude}/cap-end")}, "entities": []
        }}),
    );
    assert!(message.contains("comes after it"), "{message}");

    // A sketch behind the extrude may.
    run(
        &mut bus,
        "sketch.add_reference",
        json!({"part": part, "sketch": second, "of": edge, "kind": "line"}),
    );
}
