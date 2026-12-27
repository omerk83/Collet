//! The command path's guarantees: one undo step per transaction, exact undo (U1), exact
//! journal replay (U2), and commands that fail cleanly.

use std::sync::Arc;

use collet_commands::{
    Actor, Bus, BusError, CommandError, Entry, JournalError, Kind, MemorySink, Registry,
    ReplayError, Snapshot, read, replay,
};
use collet_core::IdSource;
use collet_doc::Project;
use proptest::prelude::*;
use serde_json::{Value, json};

/// Ids `t1`, `t2`, ... so that tests are reproducible.
struct Counter(u32);

impl IdSource for Counter {
    fn suffix(&mut self) -> String {
        self.0 += 1;
        format!("t{}", self.0)
    }
}

fn new_bus() -> (Bus, MemorySink) {
    let sink = MemorySink::default();
    let mut bus = Bus::new(
        Arc::new(Registry::builtin()),
        Snapshot::new(Project::new("Test")),
    )
    .expect("an empty project is storable")
    .with_journal(Box::new(sink.clone()));
    bus.set_ids(Box::new(Counter(0)));
    (bus, sink)
}

fn run(bus: &mut Bus, command: &str, params: Value) -> Value {
    bus.run(Actor::User, command, params)
        .unwrap_or_else(|e| panic!("{command}: {e}"))
}

fn rejected(bus: &mut Bus, command: &str, params: Value) -> String {
    let before = bus.digest().to_owned();
    let error = bus.run(Actor::User, command, params).expect_err(command);
    assert_eq!(bus.digest(), before, "a failed command changes nothing");
    assert!(
        bus.open_label().is_none(),
        "a failed command leaves no transaction open"
    );
    error.to_string()
}

fn feature_ids(bus: &Bus) -> Vec<String> {
    bus.working()
        .project
        .parts()
        .next()
        .map(|p| p.features.iter().map(|f| f.id.to_string()).collect())
        .unwrap_or_default()
}

#[test]
fn every_command_is_described_and_typed() {
    let registry = Registry::builtin();
    let names: Vec<&str> = registry.commands().map(|c| c.id.as_str()).collect();
    assert_eq!(
        names,
        [
            "annotation.add",
            "annotation.delete",
            "annotation.list",
            "annotation.set",
            "appearance.set",
            "assembly.bom",
            "assembly.create",
            "assembly.delete",
            "assembly.explode",
            "assembly.export_step",
            "assembly.get",
            "assembly.interference",
            "assembly.mass_properties",
            "assembly.mate_status",
            "assembly.pack",
            "assembly.rename",
            "balloon.add",
            "balloon.add_all",
            "balloon.delete",
            "balloon.set",
            "balloon.suggest",
            "body.rename",
            "body.set_appearance",
            "body.set_hidden",
            "component.configure",
            "component.delete",
            "component.fasten",
            "component.fix",
            "component.flexible",
            "component.hide",
            "component.insert",
            "component.insert_standard",
            "component.link",
            "component.move",
            "component.pattern",
            "component.pattern_delete",
            "component.pattern_edit",
            "component.replace",
            "component.suppress",
            "configuration.activate",
            "configuration.create",
            "configuration.delete",
            "configuration.import_csv",
            "configuration.list",
            "configuration.rename",
            "configuration.set_cell",
            "configuration.table",
            "dimension.add",
            "dimension.add_many",
            "dimension.anchors",
            "dimension.delete",
            "dimension.list",
            "dimension.model",
            "dimension.set",
            "document.replace",
            "drawing.create",
            "drawing.delete",
            "drawing.export",
            "drawing.get",
            "drawing.link",
            "drawing.property_delete",
            "drawing.property_set",
            "drawing.rename",
            "drawing.set",
            "drawing.template",
            "drawing.title_block",
            "equations.list",
            "feature.create",
            "feature.delete",
            "feature.edit",
            "feature.get",
            "feature.rename",
            "feature.reorder",
            "feature.suppress",
            "freeze.set",
            "mate.add",
            "mate.delete",
            "mate.edit",
            "mate.suppress",
            "material.list",
            "material.set",
            "model.tree",
            "parameter.delete",
            "parameter.rename",
            "parameter.set",
            "part.create",
            "part.delete",
            "part.export",
            "part.export_flat",
            "part.export_step",
            "part.import_step",
            "part.rename",
            "part.template",
            "plane.set_hidden",
            "print.check",
            "print.mass_estimate",
            "print.send_to_slicer",
            "print.slice_estimate",
            "project.set_units",
            "property.delete",
            "property.set",
            "requirement.add",
            "requirement.delete",
            "requirement.edit",
            "rollback.set",
            "sheet.add",
            "sheet.delete",
            "sheet.move",
            "sheet.set",
            "sheet.set_field",
            "sheet.set_format",
            "sketch.add",
            "sketch.add_external_reference",
            "sketch.add_reference",
            "sketch.arc_slot",
            "sketch.center_slot",
            "sketch.convert_entities",
            "sketch.extend",
            "sketch.fillet",
            "sketch.mirror",
            "sketch.move",
            "sketch.offset",
            "sketch.polygon",
            "sketch.remove",
            "sketch.set_construction",
            "sketch.set_dimension",
            "sketch.set_external_reference",
            "sketch.set_hidden",
            "sketch.slot",
            "sketch.trim",
            "sketch.update_external_references",
            "table.add",
            "table.delete",
            "table.list",
            "table.set",
            "view.add",
            "view.add_standard",
            "view.delete",
            "view.set",
        ]
    );
    for command in registry.commands() {
        assert!(
            command.description.len() >= 20,
            "{}: description",
            command.id
        );
        assert!(!command.label.is_empty(), "{}: label", command.id);
        for (what, schema) in [("params", &command.params), ("result", &command.result)] {
            assert_eq!(
                schema["type"],
                json!("object"),
                "{} {what} schema",
                command.id
            );
        }
        // Parameters are closed: a misspelt key is an error, not silently ignored.
        assert_eq!(
            command.params["additionalProperties"],
            json!(false),
            "{}",
            command.id
        );
        // Every parameter is documented for the agent.
        if let Some(properties) = command.params["properties"].as_object() {
            for (name, property) in properties {
                assert!(
                    property.get("description").is_some(),
                    "{}.{name}",
                    command.id
                );
            }
        }
    }
    let mut registry = registry;
    let again = collet_commands::builtin::commands().remove(0);
    assert!(registry.register(again).is_err(), "names are unique");
}

#[test]
fn a_transaction_is_one_undo_step_and_abort_leaves_no_trace() {
    let (mut bus, journal) = new_bus();
    let part = run(&mut bus, "part.create", json!({"name": "Bracket"}))["id"].clone();
    let start = bus.digest().to_owned();
    let lines = journal.text().lines().count();

    // Aborted: nothing in the document, the history or the journal.
    bus.begin(Actor::Agent, "Sketch and extrude")
        .expect("begins");
    bus.execute(
        "feature.create",
        json!({"part": part, "type": "builtin/sketch"}),
    )
    .expect("runs");
    assert_eq!(
        feature_ids(&bus).len(),
        1,
        "the working copy shows the change"
    );
    assert_eq!(
        bus.committed()
            .project
            .parts()
            .next()
            .expect("part")
            .features
            .len(),
        0
    );
    bus.abort().expect("aborts");
    assert_eq!(bus.digest(), start);
    assert_eq!(bus.undo_stack().len(), 1);
    assert_eq!(journal.text().lines().count(), lines);

    // Committed: three commands, one step.
    bus.begin(Actor::Agent, "Sketch and extrude")
        .expect("begins");
    bus.execute(
        "feature.create",
        json!({"part": part, "type": "builtin/sketch"}),
    )
    .expect("runs");
    bus.execute(
        "feature.create",
        json!({"part": part, "type": "builtin/extrude"}),
    )
    .expect("runs");
    bus.execute(
        "parameter.set",
        json!({"part": part, "name": "width", "expr": "40 mm"}),
    )
    .expect("runs");
    // A mutation outside a transaction and a second transaction are refused.
    assert!(matches!(
        bus.begin(Actor::User, "x"),
        Err(BusError::TransactionOpen(_))
    ));
    assert!(matches!(bus.undo(), Err(BusError::TransactionOpen(_))));
    assert!(bus.commit().expect("commits").changed);
    assert_eq!(bus.undo_stack().len(), 2);
    assert_eq!(bus.undo_stack()[1].commands.len(), 3);
    assert_eq!(bus.undo_stack()[1].actor, Actor::Agent);

    assert_eq!(bus.undo().expect("undoes"), "Sketch and extrude");
    assert_eq!(bus.digest(), start);
    assert_eq!(bus.redo().expect("redoes"), "Sketch and extrude");
    assert_eq!(feature_ids(&bus).len(), 2);

    // A new change clears redo.
    bus.undo().expect("undoes");
    run(
        &mut bus,
        "part.rename",
        json!({"part": part, "name": "Bracket 2"}),
    );
    assert!(matches!(bus.redo(), Err(BusError::NothingToRedo)));

    // A transaction that changes nothing is not a step.
    let steps = bus.undo_stack().len();
    run(
        &mut bus,
        "part.rename",
        json!({"part": part, "name": "Bracket 2"}),
    );
    assert_eq!(bus.undo_stack().len(), steps);
    assert!(matches!(
        bus.execute("part.rename", json!({"part": part, "name": "x"})),
        Err(BusError::NoTransaction)
    ));
}

#[test]
fn a_failed_command_inside_a_transaction_keeps_the_earlier_ones() {
    let (mut bus, _) = new_bus();
    let part = run(&mut bus, "part.create", json!({"name": "A"}))["id"].clone();
    bus.begin(Actor::Agent, "Turn").expect("begins");
    bus.execute(
        "feature.create",
        json!({"part": part, "type": "builtin/sketch"}),
    )
    .expect("runs");
    let error = bus
        .execute(
            "feature.suppress",
            json!({"part": part, "id": "f_nope", "suppressed": true}),
        )
        .expect_err("no such feature");
    assert!(matches!(
        error,
        BusError::Command(CommandError::NotFound {
            what: "feature",
            ..
        })
    ));
    assert_eq!(feature_ids(&bus).len(), 1);
    bus.commit().expect("commits");
    assert_eq!(bus.undo_stack().last().expect("step").commands.len(), 1);
}

#[test]
fn features_are_created_ordered_and_rolled_back_by_id() {
    let (mut bus, _) = new_bus();
    let part = run(
        &mut bus,
        "part.create",
        json!({"name": "Motor Mount", "path": "parts/mm"}),
    );
    assert_eq!(part["path"], json!("parts/mm"));
    let part = part["id"].clone();
    let create = |bus: &mut Bus, kind: &str, extra: Value| {
        let mut params = json!({"part": part, "type": format!("builtin/{kind}")});
        params
            .as_object_mut()
            .expect("object")
            .extend(extra.as_object().cloned().unwrap_or_default());
        run(bus, "feature.create", params)
    };
    let sketch = create(&mut bus, "sketch", json!({}));
    assert_eq!(
        (sketch["name"].clone(), sketch["index"].clone()),
        (json!("Sketch1"), json!(0))
    );
    let extrude = create(
        &mut bus,
        "extrude",
        json!({"definition": {"depth": "10 mm"}}),
    );
    let fillet = create(&mut bus, "fillet", json!({"name": "Corners"}));
    let (sketch, extrude, fillet) = (
        sketch["id"].clone(),
        extrude["id"].clone(),
        fillet["id"].clone(),
    );

    // With the bar in front of the fillet, a new feature lands at the bar.
    run(
        &mut bus,
        "rollback.set",
        json!({"part": part, "before": fillet}),
    );
    let cut = create(
        &mut bus,
        "extrude",
        json!({"definition": {"depth": "2 mm", "operation": "cut"}}),
    );
    assert_eq!(
        (cut["name"].clone(), cut["index"].clone()),
        (json!("Extrude2"), json!(2))
    );
    let cut = cut["id"].clone();

    let tree = run(&mut bus, "model.tree", json!({}));
    let features = tree["parts"][0]["features"]
        .as_array()
        .expect("features")
        .clone();
    let active: Vec<bool> = features
        .iter()
        .map(|f| f["active"] == json!(true))
        .collect();
    assert_eq!(active, [true, true, true, false]);
    // The operation comes with the tree, so a list can show a cut as a cut without asking
    // for every definition; features without one leave it out.
    let operations: Vec<Value> = features.iter().map(|f| f["operation"].clone()).collect();
    assert_eq!(
        operations,
        [Value::Null, Value::Null, json!("cut"), Value::Null]
    );
    assert_eq!(tree["parts"][0]["rollback_before"], fillet);

    // Deleting the feature the bar sits in front of moves the bar to the next one, or away.
    run(
        &mut bus,
        "feature.reorder",
        json!({"part": part, "id": cut}),
    );
    assert_eq!(feature_ids(&bus)[3], cut.as_str().expect("id"));
    run(
        &mut bus,
        "feature.delete",
        json!({"part": part, "id": fillet}),
    );
    assert_eq!(
        bus.committed()
            .rollback
            .values()
            .next()
            .map(|f| json!(f.as_str())),
        Some(cut.clone())
    );
    run(&mut bus, "feature.delete", json!({"part": part, "id": cut}));
    assert!(bus.committed().rollback.is_empty());

    // Edit: `set` merges keys, null removes, `definition` replaces.
    run(
        &mut bus,
        "feature.edit",
        json!({"part": part, "id": extrude, "set": {"depth": "12 mm", "operation": "new"}}),
    );
    run(
        &mut bus,
        "feature.edit",
        json!({"part": part, "id": extrude, "set": {"depth": null}}),
    );
    let got = run(
        &mut bus,
        "feature.get",
        json!({"part": part, "id": extrude}),
    );
    assert_eq!(got["definition"], json!({"operation": "new"}));

    run(
        &mut bus,
        "feature.reorder",
        json!({"part": part, "id": extrude, "before": sketch}),
    );
    assert_eq!(
        feature_ids(&bus),
        [extrude.as_str().expect("id"), sketch.as_str().expect("id")]
    );

    for (command, params) in [
        (
            "feature.reorder",
            json!({"part": part, "id": extrude, "before": extrude}),
        ),
        (
            "feature.reorder",
            json!({"part": part, "id": extrude, "before": "f_gone"}),
        ),
        ("feature.edit", json!({"part": part, "id": extrude})),
        (
            "feature.rename",
            json!({"part": part, "id": extrude, "name": "  "}),
        ),
        (
            "feature.create",
            json!({"part": "d_nope", "type": "builtin/extrude"}),
        ),
        (
            "feature.create",
            json!({"part": part, "type": "builtin/extrude", "typo": 1}),
        ),
        ("feature.create", json!({"part": part, "type": ""})),
        ("rollback.set", json!({"part": part, "before": "f_gone"})),
        ("part.create", json!({"name": "Other", "path": "parts/MM"})),
        (
            "part.create",
            json!({"name": "Other", "path": "../outside"}),
        ),
    ] {
        rejected(&mut bus, command, params);
    }
    assert!(matches!(
        bus.run(Actor::User, "no.such", json!({})),
        Err(BusError::UnknownCommand(_))
    ));
}

#[test]
fn parameters_are_checked_before_they_are_stored() {
    let (mut bus, _) = new_bus();
    let part = run(&mut bus, "part.create", json!({"name": "A"}))["id"].clone();
    let wall = run(
        &mut bus,
        "parameter.set",
        json!({"name": "wall", "expr": "3 mm"}),
    );
    assert_eq!(wall["created"], json!(true));
    assert_eq!(wall["value"], json!({"value": 3.0, "dimension": "length"}));
    let width = run(
        &mut bus,
        "parameter.set",
        json!({"part": part, "name": "width", "expr": "10 * wall"}),
    );
    assert_eq!(width["value"]["value"], json!(30.0));
    let again = run(
        &mut bus,
        "parameter.set",
        json!({"part": part, "name": "width", "expr": " wall * 20 ", "note": "outer"}),
    );
    assert_eq!(
        (again["created"].clone(), again["id"].clone()),
        (json!(false), width["id"].clone())
    );
    let stored = &bus
        .committed()
        .project
        .parts()
        .next()
        .expect("part")
        .parameters[0];
    assert_eq!(
        (stored.expr.as_str(), stored.note.as_deref()),
        ("wall * 20", Some("outer"))
    );

    run(
        &mut bus,
        "parameter.set",
        json!({"part": part, "name": "outer", "expr": "width + 1 mm"}),
    );

    let cases = [
        (
            json!({"part": part, "name": "width", "expr": "width + 1 mm"}),
            "circle",
        ),
        (
            json!({"part": part, "name": "x", "expr": "missing * 2"}),
            "missing",
        ),
        (
            json!({"part": part, "name": "x", "expr": "1 mm + 30 deg"}),
            "",
        ),
        (json!({"part": part, "name": "x", "expr": "2 +"}), ""),
        (json!({"part": part, "name": "mm", "expr": "2"}), "unit"),
        (
            json!({"part": part, "name": "2x", "expr": "2"}),
            "valid name",
        ),
        // `outer = width + 1 mm` would add an angle to a length.
        (json!({"name": "wall", "expr": "30 deg"}), "outer"),
    ];
    for (params, expect) in cases {
        let message = rejected(&mut bus, "parameter.set", params.clone());
        assert!(message.contains(expect), "{params}: {message}");
    }
    let message = rejected(&mut bus, "parameter.delete", json!({"name": "wall"}));
    assert!(message.contains("width"), "{message}");
    rejected(&mut bus, "parameter.delete", json!({"name": "nothing"}));
    rejected(
        &mut bus,
        "parameter.delete",
        json!({"part": part, "name": "width"}),
    );
    for name in ["outer", "width"] {
        run(
            &mut bus,
            "parameter.delete",
            json!({"part": part, "name": name}),
        );
    }
    run(&mut bus, "parameter.delete", json!({"name": "wall"}));
}

#[test]
fn the_journal_detects_damage_and_tolerates_a_cut_off_last_line() {
    let (mut bus, journal) = new_bus();
    let part = run(&mut bus, "part.create", json!({"name": "A"}))["id"].clone();
    run(
        &mut bus,
        "feature.create",
        json!({"part": part, "type": "builtin/sketch"}),
    );
    bus.undo().expect("undoes");
    bus.mark_saved().expect("marks");
    let text = journal.text();
    let entries = read(&text).expect("reads").entries;
    assert_eq!(entries.len(), 4);
    assert!(matches!(entries[2], Entry::Undo { .. }) && matches!(entries[3], Entry::Saved { .. }));

    let cut = &text[..text.len() - 20];
    let partial = read(cut).expect("a cut-off last line is tolerated");
    assert!(partial.truncated);
    assert_eq!(partial.entries.len(), 3);

    let tampered = text.replacen("builtin/sketch", "builtin/sketcx", 1);
    assert_eq!(read(&tampered), Err(JournalError::BrokenChain { line: 3 }));
    let reordered: String = text.lines().rev().map(|l| format!("{l}\n")).collect();
    assert!(matches!(
        read(&reordered),
        Err(JournalError::BrokenChain { line: 1 })
    ));
    let garbage = text.replacen("{\"seq\":1", "{\"seq\":", 1);
    assert!(matches!(
        read(&garbage),
        Err(JournalError::Damaged { line: 2, .. })
    ));

    // Replay refuses a start that is not the document the journal began with.
    let registry = Arc::new(Registry::builtin());
    let wrong = Snapshot::new(Project::new("Other"));
    assert!(matches!(
        replay(registry, wrong, &entries),
        Err(ReplayError::Mismatch {
            index: 0,
            what: "before"
        })
    ));
}

// ---- Property tests ---------------------------------------------------------------------------

/// An abstract step. Indices pick among what exists when the step runs (tests may count;
/// product code may not).
#[derive(Debug, Clone)]
enum Op {
    Create {
        kind: usize,
        definition: Value,
        before: Option<usize>,
    },
    Edit {
        feature: usize,
        key: usize,
        value: Value,
    },
    Delete {
        feature: usize,
    },
    Reorder {
        feature: usize,
        before: Option<usize>,
    },
    Suppress {
        feature: usize,
        on: bool,
    },
    Rename {
        feature: usize,
        name: String,
    },
    Rollback {
        before: Option<usize>,
    },
    SetParameter {
        global: bool,
        name: usize,
        expr: usize,
    },
    DeleteParameter {
        global: bool,
        name: usize,
    },
    SketchAdd {
        feature: usize,
        named: bool,
        n: usize,
    },
    SketchRemove {
        feature: usize,
        n: usize,
    },
    SketchDimension {
        feature: usize,
        n: usize,
        expr: usize,
    },
    SketchMove {
        feature: usize,
        n: usize,
        to: usize,
    },
    SketchConstruction {
        feature: usize,
        n: usize,
        on: bool,
    },
    Bad,
    Undo,
    Redo,
    Begin,
    Commit,
    Abort,
}

const KINDS: [&str; 4] = ["sketch", "extrude", "fillet", "chamfer"];
const KEYS: [&str; 3] = ["depth", "radius", "profile"];
const NAMES: [&str; 4] = ["a", "b", "width", "n"];
const EXPRS: [&str; 7] = [
    "40 mm",
    "a + 2 mm",
    "b * 2",
    "n",
    "4",
    "width / 2",
    "30 deg",
];

fn small_value() -> impl Strategy<Value = Value> {
    prop_oneof![
        Just(Value::Null),
        "[a-z0-9 ]{0,6}".prop_map(Value::from),
        (-50i32..50).prop_map(|n| json!(f64::from(n) / 4.0)),
        prop::collection::vec(0u8..9, 0..3).prop_map(|v| json!({ "list": v })),
    ]
}

fn op() -> impl Strategy<Value = Op> {
    let index = || 0usize..8;
    let maybe = || prop::option::of(0usize..8);
    prop_oneof![
        6 => (index(), small_value(), maybe()).prop_map(|(kind, v, before)| Op::Create {
            kind,
            definition: json!({ "depth": v }),
            before
        }),
        3 => (index(), index(), small_value())
            .prop_map(|(feature, key, value)| Op::Edit { feature, key, value }),
        2 => index().prop_map(|feature| Op::Delete { feature }),
        3 => (index(), maybe()).prop_map(|(feature, before)| Op::Reorder { feature, before }),
        2 => (index(), any::<bool>()).prop_map(|(feature, on)| Op::Suppress { feature, on }),
        1 => (index(), "[A-Za-z ]{0,6}").prop_map(|(feature, name)| Op::Rename { feature, name }),
        2 => maybe().prop_map(|before| Op::Rollback { before }),
        4 => (any::<bool>(), index(), index())
            .prop_map(|(global, name, expr)| Op::SetParameter { global, name, expr }),
        1 => (any::<bool>(), index()).prop_map(|(global, name)| Op::DeleteParameter { global, name }),
        4 => (index(), any::<bool>(), index())
            .prop_map(|(feature, named, n)| Op::SketchAdd { feature, named, n }),
        2 => (index(), index()).prop_map(|(feature, n)| Op::SketchRemove { feature, n }),
        2 => (index(), index(), index())
            .prop_map(|(feature, n, expr)| Op::SketchDimension { feature, n, expr }),
        2 => (index(), index(), index())
            .prop_map(|(feature, n, to)| Op::SketchMove { feature, n, to }),
        2 => (index(), index(), any::<bool>())
            .prop_map(|(feature, n, on)| Op::SketchConstruction { feature, n, on }),
        1 => Just(Op::Bad),
        4 => Just(Op::Undo),
        2 => Just(Op::Redo),
        2 => Just(Op::Begin),
        2 => Just(Op::Commit),
        1 => Just(Op::Abort),
    ]
}

/// Runs one step. Errors are fine (the step may not apply); they must change nothing.
fn apply(bus: &mut Bus, part: &Value, op: &Op) {
    let features = feature_ids(bus);
    let pick = |i: usize| -> Value {
        if features.is_empty() {
            json!("f_none")
        } else {
            json!(features[i % features.len()])
        }
    };
    let (command, params) = match op {
        Op::Undo => return drop(bus.undo()),
        Op::Redo => return drop(bus.redo()),
        Op::Begin => return drop(bus.begin(Actor::Agent, "turn")),
        Op::Commit => return drop(bus.commit()),
        Op::Abort => return drop(bus.abort()),
        Op::Create {
            kind,
            definition,
            before,
        } => (
            "feature.create",
            json!({
                "part": part,
                "type": format!("builtin/{}", KINDS[kind % KINDS.len()]),
                "definition": definition,
                "before": before.map(pick),
            }),
        ),
        Op::Edit {
            feature,
            key,
            value,
        } => (
            "feature.edit",
            json!({"part": part, "id": pick(*feature), "set": {KEYS[key % KEYS.len()]: value}}),
        ),
        Op::Delete { feature } => (
            "feature.delete",
            json!({"part": part, "id": pick(*feature)}),
        ),
        Op::Reorder { feature, before } => (
            "feature.reorder",
            json!({"part": part, "id": pick(*feature), "before": before.map(pick)}),
        ),
        Op::Suppress { feature, on } => (
            "feature.suppress",
            json!({"part": part, "id": pick(*feature), "suppressed": on}),
        ),
        Op::Rename { feature, name } => (
            "feature.rename",
            json!({"part": part, "id": pick(*feature), "name": name}),
        ),
        Op::Rollback { before } => (
            "rollback.set",
            json!({"part": part, "before": before.map(pick)}),
        ),
        Op::SetParameter { global, name, expr } => (
            "parameter.set",
            json!({
                "part": if *global { Value::Null } else { part.clone() },
                "name": NAMES[name % NAMES.len()],
                "expr": EXPRS[expr % EXPRS.len()],
            }),
        ),
        Op::DeleteParameter { global, name } => (
            "parameter.delete",
            json!({
                "part": if *global { Value::Null } else { part.clone() },
                "name": NAMES[name % NAMES.len()],
            }),
        ),
        Op::SketchAdd { feature, named, n } => {
            // With ids given, or left to the command to mint (replay must mint the same).
            let (mut line, mut length) = (
                json!({"line": {"from": [0, 0], "to": [*n, 1]}}),
                json!({"distance": {"of": [format!("e_s{n}")]}, "value": "5 mm"}),
            );
            if *named {
                line["id"] = json!(format!("e_s{n}"));
                length["id"] = json!(format!("c_s{n}"));
            }
            (
                "sketch.add",
                json!({"part": part, "sketch": pick(*feature),
                       "entities": [line], "dimensions": [length]}),
            )
        }
        Op::SketchRemove { feature, n } => (
            "sketch.remove",
            json!({"part": part, "sketch": pick(*feature), "ids": [format!("e_s{n}")]}),
        ),
        Op::SketchDimension { feature, n, expr } => (
            "sketch.set_dimension",
            json!({"part": part, "sketch": pick(*feature), "id": format!("c_s{n}"),
                   "value": EXPRS[expr % EXPRS.len()]}),
        ),
        Op::SketchMove { feature, n, to } => (
            "sketch.move",
            json!({"part": part, "sketch": pick(*feature),
                   "entities": [{"id": format!("e_s{n}"), "line": {"from": [0, 0], "to": [*to, 2]}}]}),
        ),
        Op::SketchConstruction { feature, n, on } => (
            "sketch.set_construction",
            json!({"part": part, "sketch": pick(*feature), "ids": [format!("e_s{n}")],
                   "construction": on}),
        ),
        Op::Bad => (
            "feature.rename",
            json!({"part": part, "id": "f_missing", "name": "x"}),
        ),
    };
    // Inside an open transaction the command joins it; otherwise it is its own step.
    let working = bus.working().clone();
    let result = if bus.open_label().is_some() {
        bus.execute(command, params)
    } else {
        bus.run(Actor::User, command, params)
    };
    if result.is_err() {
        assert_eq!(
            bus.working(),
            &working,
            "a failed command changed the document"
        );
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(150))]

    /// U1: undoing every step, one by one, walks back through byte-identical documents, and
    /// redoing walks forward through them again.
    #[test]
    fn u1_undo_is_exact(ops in prop::collection::vec(op(), 1..40)) {
        let (mut bus, _) = new_bus();
        let part = run(&mut bus, "part.create", json!({"name": "P"}))["id"].clone();
        for op in &ops {
            apply(&mut bus, &part, op);
        }
        let _ = bus.abort();
        while bus.redo().is_ok() {}

        // The states the history claims, newest first, with their canonical bytes.
        let mut expected = vec![bus.committed().canonical().expect("storable")];
        let mut steps = 0;
        while bus.undo().is_ok() {
            steps += 1;
            expected.push(bus.committed().canonical().expect("storable"));
        }
        // Fully undone: an empty project, byte for byte.
        let empty = Snapshot::new(Project::new("Test")).canonical().expect("storable");
        prop_assert_eq!(expected.last().expect("at least one state"), &empty);
        for back in (0..steps).rev() {
            bus.redo().expect("redo is available");
            prop_assert_eq!(&bus.committed().canonical().expect("storable"), &expected[back]);
        }
        prop_assert!(bus.redo().is_err());
    }

    /// U2: replaying the journal on the starting document reproduces the final document,
    /// including every minted id, through undo, redo, aborted and failed commands.
    #[test]
    fn u2_journal_replay_is_exact(ops in prop::collection::vec(op(), 1..40)) {
        let (mut bus, journal) = new_bus();
        let part = run(&mut bus, "part.create", json!({"name": "P"}))["id"].clone();
        for op in &ops {
            apply(&mut bus, &part, op);
        }
        let _ = bus.abort();

        let read_back = read(&journal.text()).expect("the journal is intact");
        prop_assert!(!read_back.truncated);
        let start = Snapshot::new(Project::new("Test"));
        let replayed = replay(Arc::new(Registry::builtin()), start, &read_back.entries)
            .expect("replays");
        prop_assert_eq!(&replayed, bus.committed());
        prop_assert_eq!(replayed.canonical().expect("storable"), bus.committed().canonical().expect("storable"));
    }
}

#[test]
fn kinds_are_what_they_say() {
    let registry = Registry::builtin();
    let queries: Vec<&str> = registry
        .commands()
        .filter(|c| c.kind == Kind::Query)
        .map(|c| c.id.as_str())
        .collect();
    assert_eq!(
        queries,
        [
            "assembly.get",
            "configuration.list",
            "configuration.table",
            "drawing.get",
            "drawing.template",
            "equations.list",
            "feature.get",
            "material.list",
            "model.tree",
            "part.template"
        ]
    );
}

#[test]
fn body_looks_are_kept_by_the_bodys_key_checked_and_dropped_with_their_feature() {
    let (mut bus, _) = new_bus();
    let part = run(&mut bus, "part.create", json!({"name": "P"}))["id"].clone();
    let feature = run(
        &mut bus,
        "feature.create",
        json!({"part": part, "type": "builtin/extrude",
               "definition": {"depth": "10 mm"}}),
    )["id"]
        .clone();
    let key = format!("{}/0", feature.as_str().expect("an id"));
    let looks = |bus: &Bus| {
        bus.working()
            .project
            .parts()
            .next()
            .expect("part")
            .bodies
            .clone()
    };
    let at = json!({"part": part, "feature": feature});
    let with = |extra: Value| {
        let mut params = at.clone();
        params
            .as_object_mut()
            .expect("object")
            .extend(extra.as_object().cloned().unwrap_or_default());
        params
    };

    run(&mut bus, "body.set_hidden", with(json!({"hidden": true})));
    run(
        &mut bus,
        "body.set_appearance",
        with(json!({"color": "#C0392B"})),
    );
    run(&mut bus, "body.rename", with(json!({"name": " Lug "})));
    let look = looks(&bus)[&key].clone();
    assert_eq!(
        (look.hidden, look.color.as_deref(), look.name.as_deref()),
        (true, Some("#c0392b"), Some("Lug"))
    );

    // Bad input changes nothing.
    rejected(
        &mut bus,
        "body.set_appearance",
        with(json!({"color": "red"})),
    );
    rejected(&mut bus, "body.rename", with(json!({"name": "  "})));
    let unknown = json!({"part": part, "feature": "f_nosuch1"});
    rejected(&mut bus, "body.set_hidden", {
        let mut p = unknown;
        p["hidden"] = json!(true);
        p
    });

    // Putting everything back removes the entry, so the file says nothing about it.
    run(&mut bus, "body.set_hidden", with(json!({"hidden": false})));
    run(&mut bus, "body.set_appearance", with(json!({})));
    run(&mut bus, "body.rename", with(json!({})));
    assert!(looks(&bus).is_empty());

    // Deleting the feature takes its looks along; undo brings both back.
    run(&mut bus, "body.set_hidden", with(json!({"hidden": true})));
    run(
        &mut bus,
        "feature.delete",
        json!({"part": part, "id": feature}),
    );
    assert!(looks(&bus).is_empty());
    bus.undo().expect("undoes");
    assert!(looks(&bus)[&key].hidden);
}

/// Every assembly and mate command: each is one step that undo takes back exactly (U1), and
/// replaying the journal gives the same document (U2).
#[test]
fn assembly_commands_undo_and_replay_exactly() {
    let (mut bus, journal) = new_bus();
    let part = run(&mut bus, "part.create", json!({"name": "Plate"}))["id"].clone();
    let other = run(&mut bus, "part.create", json!({"name": "Pin"}))["id"].clone();
    let asm = run(&mut bus, "assembly.create", json!({"name": "Box"}))["id"].clone();
    let sub = run(&mut bus, "assembly.create", json!({"name": "Sub"}))["id"].clone();
    let start = bus.undo_stack().len();
    let mut digests = vec![bus.digest().to_owned()];
    let mut step = |bus: &mut Bus, command: &str, params: Value| {
        let result = run(bus, command, params);
        if bus.undo_stack().len() + 1 > digests.len() + start {
            digests.push(bus.digest().to_owned());
        }
        result
    };
    let plate = step(
        &mut bus,
        "component.insert",
        json!({"assembly": asm, "document": part}),
    );
    assert_eq!(plate["name"], "Plate<1>");
    let pin = step(
        &mut bus,
        "component.insert",
        json!({"assembly": asm, "document": part}),
    );
    assert_eq!(pin["name"], "Plate<2>");
    let (a, b) = (plate["id"].clone(), pin["id"].clone());
    let inner = step(
        &mut bus,
        "component.insert",
        json!({"assembly": asm, "document": sub, "flexible": true}),
    )["id"]
        .clone();
    let pose = json!({"position": [1.0, 2.0, 3.0], "rotation": [1.0, 0.0, 0.0, 0.0]});
    step(
        &mut bus,
        "component.replace",
        json!({"assembly": asm, "component": b, "document": other}),
    );
    step(
        &mut bus,
        "component.move",
        json!({"assembly": asm, "poses": {b.as_str().expect("an id"): pose}}),
    );
    step(
        &mut bus,
        "component.fix",
        json!({"assembly": asm, "components": [b], "fixed": true}),
    );
    step(
        &mut bus,
        "component.hide",
        json!({"assembly": asm, "components": [a], "hidden": true}),
    );
    step(
        &mut bus,
        "component.suppress",
        json!({"assembly": asm, "components": [a], "suppressed": true}),
    );
    step(
        &mut bus,
        "component.flexible",
        json!({"assembly": asm, "components": [inner], "flexible": false}),
    );
    step(
        &mut bus,
        "component.configure",
        json!({"assembly": asm, "components": [a]}),
    );
    step(
        &mut bus,
        "component.link",
        json!({"assembly": asm, "links": [{"component": a, "seen": {"content": "abc"}}]}),
    );
    let row = |count| {
        json!({"kind": "linear",
               "first": {"direction": [1.0, 0.0, 0.0], "spacing": 20.0, "count": count}})
    };
    let pattern = step(
        &mut bus,
        "component.pattern",
        json!({"assembly": asm, "components": [b], "shape": row(3)}),
    );
    step(
        &mut bus,
        "component.pattern_edit",
        json!({"assembly": asm, "pattern": pattern["id"], "shape": row(4)}),
    );
    step(
        &mut bus,
        "component.pattern_delete",
        json!({"assembly": asm, "pattern": pattern["id"]}),
    );
    step(
        &mut bus,
        "assembly.explode",
        json!({"assembly": asm, "steps": [{"components": [b], "offset": [0.0, 0.0, 40.0]}]}),
    );
    let mate = step(
        &mut bus,
        "mate.add",
        json!({"assembly": asm, "kind": "distance", "value": "5 mm",
               "a": {"component": [a], "datum": "XY"}, "b": {"component": [b], "datum": "XY"}}),
    );
    step(
        &mut bus,
        "mate.edit",
        json!({"assembly": asm, "mate": mate["id"], "kind": "lock"}),
    );
    step(
        &mut bus,
        "mate.suppress",
        json!({"assembly": asm, "mates": [mate["id"]], "suppressed": true}),
    );
    step(
        &mut bus,
        "assembly.rename",
        json!({"assembly": asm, "name": "Case"}),
    );
    step(
        &mut bus,
        "mate.delete",
        json!({"assembly": asm, "mates": [mate["id"]]}),
    );
    step(
        &mut bus,
        "component.delete",
        json!({"assembly": asm, "components": [inner]}),
    );
    step(&mut bus, "assembly.delete", json!({"assembly": sub}));

    // What cannot be done changes nothing.
    for (command, params, says) in [
        (
            "component.insert",
            json!({"assembly": asm, "document": asm}),
            "contain itself",
        ),
        (
            "component.insert",
            json!({"assembly": asm, "path": "x.colletprt"}),
            "cannot open files",
        ),
        (
            "component.move",
            json!({"assembly": asm, "poses": {b.as_str().expect("an id"): {
                "position": [0.0, 0.0, 0.0], "rotation": [1.0, 0.0, 0.0, 0.0]}}}),
            "is fixed",
        ),
        (
            "mate.add",
            json!({"assembly": asm, "kind": "distance",
                   "a": {"component": [a], "datum": "XY"}, "b": {"component": [b], "datum": "XY"}}),
            "needs a `value`",
        ),
        (
            "mate.add",
            json!({"assembly": asm, "kind": "coincident",
                   "a": {"component": [a], "datum": "XY"}, "b": {"component": [a], "datum": "XZ"}}),
            "different components",
        ),
    ] {
        let why = rejected(&mut bus, command, params);
        assert!(why.contains(says), "{command}: {why}");
    }

    let end = bus.committed().clone();
    let read_back = read(&journal.text()).expect("the journal is intact");
    let replayed = replay(
        Arc::new(Registry::builtin()),
        Snapshot::new(Project::new("Test")),
        &read_back.entries,
    )
    .expect("replays");
    assert_eq!(replayed, end);

    for want in digests.iter().rev().skip(1) {
        bus.undo().expect("undoes");
        assert_eq!(bus.digest(), want);
    }
    assert_eq!(bus.undo_stack().len(), start);
    while bus.redo().is_ok() {}
    assert_eq!(bus.committed(), &end);
}
