//! The sketch tool commands: what they write, that untouched items keep their stored form,
//! that parameters drive the dimensions they add, and exact undo (U1).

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

fn new_bus() -> Bus {
    let mut bus = Bus::new(
        Arc::new(Registry::builtin()),
        Snapshot::new(Project::new("Test")),
    )
    .expect("an empty project is storable");
    bus.set_ids(Box::new(Counter(0)));
    bus
}

fn run(bus: &mut Bus, command: &str, params: Value) -> Value {
    bus.run(Actor::User, command, params)
        .unwrap_or_else(|e| panic!("{command}: {e}"))
}

/// A part with a 40 by 20 rectangle sketch (the width dimension stored as a plain number)
/// and a line crossing it at x = 10.
fn rectangle(bus: &mut Bus) -> (Value, Value) {
    let part = run(bus, "part.create", json!({"name": "P"}))["id"].clone();
    let sketch = run(
        bus,
        "feature.create",
        json!({"part": part, "type": "builtin/sketch"}),
    )["id"]
        .clone();
    run(
        bus,
        "sketch.add",
        json!({"part": part, "sketch": sketch,
        "entities": [
            {"id": "e_b", "line": {"from": [0, 0], "to": [40, 0]}},
            {"id": "e_r", "line": {"from": [40, 0], "to": [40, 20]}},
            {"id": "e_t", "line": {"from": [40, 20], "to": [0, 20]}},
            {"id": "e_l", "line": {"from": [0, 20], "to": [0, 0]}},
            {"id": "e_v", "line": {"from": [10, -5], "to": [10, 25]}}
        ],
        "constraints": [
            {"id": "c_1", "coincident": ["e_b.end", "e_r.start"]},
            {"id": "c_2", "coincident": ["e_r.end", "e_t.start"]},
            {"id": "c_3", "coincident": ["e_t.end", "e_l.start"]},
            {"id": "c_4", "coincident": ["e_l.end", "e_b.start"]},
            {"id": "c_5", "horizontal": ["e_b"]},
            {"id": "c_6", "vertical": ["e_r"]},
            {"id": "c_7", "horizontal": ["e_t"]},
            {"id": "c_8", "vertical": ["e_l"]},
            {"id": "c_9", "coincident": ["e_b.start", "origin"]}
        ],
        "dimensions": [
            {"id": "c_w", "distance": {"of": ["e_b"]}, "value": 40},
            {"id": "c_h", "distance": {"of": ["e_r"]}, "value": "20 mm"}
        ]}),
    );
    (part, sketch)
}

/// The stored definition of the sketch (the test project has one part).
fn definition(bus: &Bus, _part: &Value, sketch: &Value) -> Value {
    let part = bus.working().project.parts().next().expect("part").clone();
    let feature = part
        .features
        .iter()
        .find(|f| Some(f.id.as_str()) == sketch.as_str())
        .expect("sketch");
    Value::Object(feature.definition.clone())
}

fn item<'a>(list: &'a Value, id: &str) -> Option<&'a Value> {
    list.as_array()?
        .iter()
        .find(|x| x["id"].as_str() == Some(id))
}

#[test]
fn trim_writes_only_what_it_touched_and_undoes_exactly() {
    let mut bus = new_bus();
    let (part, sketch) = rectangle(&mut bus);
    let before = bus.committed().canonical().expect("storable");
    let result = run(
        &mut bus,
        "sketch.trim",
        json!({"part": part, "sketch": sketch, "entity": "e_v", "at": [10, -3]}),
    );
    assert_eq!(result["changed"], json!(["e_v"]));
    assert_eq!(result["added"], json!(["c_t3"]));
    let d = definition(&bus, &part, &sketch);
    assert_eq!(
        item(&d["entities"], "e_v").expect("e_v")["line"],
        json!({"from": [10, 0], "to": [10, 25]})
    );
    assert_eq!(
        item(&d["constraints"], "c_t3").expect("join"),
        &json!({"id": "c_t3", "on": ["e_v.start", "e_b"]})
    );
    // The width dimension was not touched: its plain number is still a number.
    assert_eq!(
        item(&d["dimensions"], "c_w").expect("c_w")["value"],
        json!(40)
    );
    // One undo step, byte for byte.
    bus.undo().expect("undo");
    assert_eq!(bus.committed().canonical().expect("storable"), before);
    bus.redo().expect("redo");
    assert_eq!(
        definition(&bus, &part, &sketch),
        d,
        "redo gives the same sketch"
    );
}

#[test]
fn a_parameter_drives_the_dimensions_a_tool_adds() {
    let mut bus = new_bus();
    let (part, sketch) = rectangle(&mut bus);
    run(
        &mut bus,
        "parameter.set",
        json!({"part": part, "name": "corner_r", "expr": "4 mm"}),
    );
    let result = run(
        &mut bus,
        "sketch.fillet",
        json!({"part": part, "sketch": sketch, "entities": ["e_b", "e_r"], "radius": "corner_r"}),
    );
    let d = definition(&bus, &part, &sketch);
    let radius = d["dimensions"]
        .as_array()
        .expect("dimensions")
        .iter()
        .find(|x| x.get("radius").is_some())
        .expect("radius dimension");
    assert_eq!(radius["value"], json!("corner_r"));
    assert_eq!(
        item(&d["entities"], "e_b").expect("e_b")["line"],
        json!({"from": [0, 0], "to": [36, 0]})
    );
    assert!(
        result["changed"]
            .as_array()
            .expect("changed")
            .contains(&json!("c_w")),
        "the width now runs to the corner point"
    );
}

#[test]
fn a_tool_on_a_missing_entity_or_with_a_bad_value_changes_nothing() {
    let mut bus = new_bus();
    let (part, sketch) = rectangle(&mut bus);
    let before = bus.digest().to_owned();
    for (command, params, expected) in [
        (
            "sketch.trim",
            json!({"part": part, "sketch": sketch, "entity": "e_zz", "at": [0, 0]}),
            "no entity `e_zz`",
        ),
        (
            "sketch.offset",
            json!({"part": part, "sketch": sketch, "entities": ["e_b"], "distance": "nope"}),
            "distance `nope`",
        ),
        (
            "sketch.fillet",
            json!({"part": part, "sketch": sketch, "entities": ["e_b", "e_t"], "radius": "2"}),
            "do not meet",
        ),
    ] {
        let error = bus
            .run(Actor::User, command, params)
            .expect_err(command)
            .to_string();
        assert!(error.contains(expected), "{command}: {error}");
        assert_eq!(bus.digest(), before);
    }
}

#[test]
fn every_tool_is_one_exact_undo_step() {
    let mut bus = new_bus();
    let (part, sketch) = rectangle(&mut bus);
    let p = |extra: Value| {
        let mut params = json!({"part": part, "sketch": sketch});
        params
            .as_object_mut()
            .expect("object")
            .extend(extra.as_object().expect("object").clone());
        params
    };
    let steps = [
        ("sketch.trim", p(json!({"entity": "e_v", "at": [10, 5]}))),
        ("sketch.extend", p(json!({"entity": "e_v", "end": "end"}))),
        (
            "sketch.offset",
            p(json!({"entities": ["e_b", "e_r", "e_t", "e_l"], "distance": "2 mm"})),
        ),
        (
            "sketch.mirror",
            p(json!({"entities": ["e_r"], "about": "e_v"})),
        ),
        (
            "sketch.fillet",
            p(json!({"entities": ["e_t", "e_l"], "radius": "3 mm"})),
        ),
        (
            "sketch.slot",
            p(json!({"from": [60, 0], "to": [80, 0], "width": "6 mm"})),
        ),
        (
            "sketch.polygon",
            p(json!({"center": [100, 0], "corner": [110, 0], "sides": 6})),
        ),
    ];
    let mut states = vec![bus.committed().canonical().expect("storable")];
    for (command, params) in steps {
        run(&mut bus, command, params);
        states.push(bus.committed().canonical().expect("storable"));
    }
    for expected in states.iter().rev().skip(1) {
        bus.undo().expect("undo");
        assert_eq!(&bus.committed().canonical().expect("storable"), expected);
    }
}
