//! Folding undo steps: one undo returns to before them all, redo restores the end state.

use std::sync::Arc;

use collet_commands::{Actor, Bus, Registry, Snapshot};
use collet_core::IdSource;
use collet_doc::Project;
use serde_json::{Value, json};

struct Counter(u32);

impl IdSource for Counter {
    fn suffix(&mut self) -> String {
        self.0 += 1;
        format!("t{}", self.0)
    }
}

fn run(bus: &mut Bus, command: &str, params: Value) -> Value {
    bus.run(Actor::User, command, params)
        .unwrap_or_else(|e| panic!("{command}: {e}"))
}

#[test]
fn a_fold_is_one_undo_step() {
    let mut bus = Bus::new(
        Arc::new(Registry::builtin()),
        Snapshot::new(Project::new("Test")),
    )
    .expect("storable");
    bus.set_ids(Box::new(Counter(0)));
    let part = run(&mut bus, "part.create", json!({"name": "P"}))["id"].clone();
    let start = bus.digest().to_owned();
    let depth = bus.undo_stack().len();
    let sketch = run(
        &mut bus,
        "feature.create",
        json!({"part": part, "type": "builtin/sketch"}),
    )["id"]
        .clone();
    for i in 0..3 {
        run(
            &mut bus,
            "sketch.add",
            json!({"part": part, "sketch": sketch,
                "entities": [{"id": format!("e_{i}"),
                    "line": {"from": [0, i], "to": [10, i]}}]}),
        );
    }
    let end = bus.digest().to_owned();
    assert_eq!(bus.undo_stack().len(), depth + 4);
    assert!(bus.fold(4, "Sketch1").expect("folds"));
    assert_eq!(bus.undo_stack().len(), depth + 1);
    assert_eq!(bus.undo_stack().last().expect("a step").label, "Sketch1");
    assert_eq!(bus.digest(), end, "a fold leaves the document alone");
    assert_eq!(bus.undo().expect("undoes"), "Sketch1");
    assert_eq!(bus.digest(), start);
    assert_eq!(bus.redo().expect("redoes"), "Sketch1");
    assert_eq!(bus.digest(), end);
}

#[test]
fn a_fold_of_fewer_than_two_steps_does_nothing() {
    let mut bus = Bus::new(
        Arc::new(Registry::builtin()),
        Snapshot::new(Project::new("Test")),
    )
    .expect("storable");
    run(&mut bus, "part.create", json!({"name": "P"}));
    assert!(!bus.fold(1, "x").expect("ok"));
    assert!(!bus.fold(5, "x").expect("ok"));
    assert_eq!(bus.undo_stack().len(), 1);
}
