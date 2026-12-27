//! `project.set_units`: a document that holds no numbers yet changes units; one that does
//! refuses, so that nothing changes size.

use std::sync::Arc;

use collet_commands::{Actor, Bus, Registry, Snapshot};
use collet_core::Unit;
use collet_doc::Project;
use serde_json::{Value, json};

fn bus() -> Bus {
    Bus::new(
        Arc::new(Registry::builtin()),
        Snapshot::new(Project::new("Test")),
    )
    .expect("storable")
}

fn run(bus: &mut Bus, command: &str, params: Value) -> Result<Value, String> {
    bus.run(Actor::User, command, params)
        .map_err(|e| e.to_string())
}

#[test]
fn an_empty_part_takes_inches_and_undo_gives_millimetres_back() {
    let mut bus = bus();
    run(&mut bus, "part.create", json!({"name": "Bracket"})).expect("a part");
    let set = run(&mut bus, "project.set_units", json!({"length": "in"})).expect("set");
    assert_eq!(set["length"], "in");
    assert_eq!(bus.working().project.units.length, Unit::In);
    assert_eq!(bus.working().project.units.angle, Unit::Deg);
    bus.undo().expect("undoes");
    assert_eq!(bus.working().project.units.length, Unit::Mm);
}

#[test]
fn a_parameter_stays_as_it_was_typed() {
    let mut bus = bus();
    run(
        &mut bus,
        "parameter.set",
        json!({"name": "width", "expr": "40"}),
    )
    .expect("a parameter");
    run(&mut bus, "project.set_units", json!({"length": "in"})).expect("set");
    assert_eq!(bus.working().project.parameters[0].expr, "40");
}

#[test]
fn a_unit_of_the_wrong_kind_is_refused() {
    let mut bus = bus();
    for params in [
        json!({"length": "deg"}),
        json!({"length": "mm", "angle": "in"}),
    ] {
        assert!(run(&mut bus, "project.set_units", params).is_err());
    }
}
