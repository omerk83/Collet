//! `part.delete`: one undo step back to the original snapshot, and the refusals.

use std::sync::Arc;

use collet_commands::{Actor, Bus, BusError, CommandError, Registry, Snapshot};
use collet_core::{DocId, IdSource};
use collet_doc::Project;
use serde_json::{Value, json};

struct Counter(u32);

impl IdSource for Counter {
    fn suffix(&mut self) -> String {
        self.0 += 1;
        format!("t{}", self.0)
    }
}

fn bus() -> Bus {
    let mut bus = Bus::new(
        Arc::new(Registry::builtin()),
        Snapshot::new(Project::new("Test")),
    )
    .expect("storable");
    bus.set_ids(Box::new(Counter(0)));
    bus
}

fn run(bus: &mut Bus, command: &str, params: Value) -> Value {
    bus.run(Actor::User, command, params)
        .unwrap_or_else(|e| panic!("{command}: {e}"))
}

fn id_of(value: &Value) -> DocId {
    value["id"]
        .as_str()
        .expect("an id")
        .parse()
        .expect("a document id")
}

fn rejected(error: BusError) -> String {
    match error {
        BusError::Command(CommandError::Rejected(message)) => message,
        other => panic!("expected a rejected command, got {other}"),
    }
}

#[test]
fn delete_then_undo_restores_the_original_snapshot() {
    let mut bus = bus();
    let first = run(&mut bus, "part.create", json!({"name": "Keep"}));
    let second = run(&mut bus, "part.create", json!({"name": "Drop"}));
    let original = bus.committed().clone();
    let depth = bus.undo_stack().len();

    let done = run(
        &mut bus,
        "part.delete",
        json!({"part": second["id"].clone()}),
    );
    assert_eq!(done, json!({}));
    assert_eq!(bus.undo_stack().len(), depth + 1, "one undo step");
    assert!(bus.committed().project.part(&id_of(&second)).is_none());
    assert_eq!(bus.undo().expect("undoes"), "Delete part");
    assert_eq!(bus.committed(), &original);

    let id = id_of(&first);
    assert_eq!(
        bus.committed()
            .project
            .part(&id)
            .map(|part| part.name.as_str()),
        Some("Keep")
    );
}

#[test]
fn deleting_an_unknown_part_or_the_only_part_changes_nothing() {
    let mut bus = bus();
    let only = run(&mut bus, "part.create", json!({"name": "Only"}));
    let before = bus.committed().clone();

    let missing = bus
        .run(Actor::User, "part.delete", json!({"part": "d_missing"}))
        .expect_err("unknown");
    assert!(
        rejected(missing).contains("there is no part `d_missing`"),
        "unknown id"
    );
    assert_eq!(bus.committed(), &before);

    let alone = bus
        .run(
            Actor::User,
            "part.delete",
            json!({"part": only["id"].clone()}),
        )
        .expect_err("only part");
    assert!(
        rejected(alone).contains("only part"),
        "the only part is kept"
    );
    assert_eq!(bus.committed(), &before);
}
