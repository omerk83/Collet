//! Equations between dimensions (R8-12) through a real session: a dimension that names
//! another, a feature that names a dimension, renames that rewrite the uses, a circle, and the
//! file round trip.
#![allow(clippy::unwrap_used)]

use std::path::PathBuf;

use collet_app_core::{KernelChoice, Session};
use collet_commands::Actor;
use serde_json::{Value, json};

fn temp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("collet-equations-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

struct Model {
    session: Session,
    part: Value,
}

impl Model {
    fn new(name: &str) -> Model {
        let mut session = Session::create(&temp(name), "Test").unwrap();
        session.use_kernel(KernelChoice::Mock).unwrap();
        let part = session
            .run(Actor::Cli, "part.create", json!({"name": "Plate"}))
            .unwrap()["id"]
            .clone();
        Model { session, part }
    }

    fn run(&mut self, command: &str, mut params: Value) -> Result<Value, String> {
        params["part"] = self.part.clone();
        self.session
            .run(Actor::Cli, command, params)
            .map_err(|e| e.to_string())
    }

    fn report(&mut self) -> Value {
        self.session.rebuild()["parts"][0].clone()
    }

    fn volume(&mut self) -> f64 {
        self.report()["bodies"][0]["volume"]
            .as_f64()
            .unwrap_or(f64::NAN)
    }

    fn feature(&mut self, id: &Value) -> Value {
        self.run("feature.get", json!({"id": id})).unwrap()
    }

    /// A rectangle sketch: width D1 = 40 mm, height D2 = D1 / 2; an extrude 10 mm deep, as
    /// half of D2 of the sketch.
    fn plate(&mut self) -> (Value, Value) {
        let sketch = self
            .run(
                "feature.create",
                json!({"type": "builtin/sketch", "definition": {"plane": {"datum": "XY"}}}),
            )
            .unwrap()["id"]
            .clone();
        self.run(
            "sketch.add",
            json!({"sketch": sketch,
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
                {"id": "c_6", "vertical": ["e_r"]},
                {"id": "c_7", "horizontal": ["e_t"]},
                {"id": "c_8", "vertical": ["e_l"]},
                {"id": "c_9", "coincident": ["e_b.start", "origin"]}
            ],
            "dimensions": [
                {"id": "c_w", "distance": {"of": ["e_b"]}, "value": "40 mm"},
                {"id": "c_h", "distance": {"of": ["e_r"]}, "value": "D1 / 2"}
            ]}),
        )
        .unwrap();
        let extrude = self
            .run(
                "feature.create",
                json!({"type": "builtin/extrude",
                "definition": {"profile": {"sketch": sketch}, "depth": "D2@Sketch1 / 2"}}),
            )
            .unwrap()["id"]
            .clone();
        (sketch, extrude)
    }
}

#[test]
fn new_dimensions_get_names_and_the_equations_drive_the_geometry() {
    let mut m = Model::new("drive");
    let (sketch, _) = m.plate();
    let stored = m.feature(&sketch)["definition"].clone();
    assert_eq!(stored["dimensions"][0]["name"], "D1", "{stored}");
    assert_eq!(stored["dimensions"][1]["name"], "D2", "{stored}");
    assert_eq!(m.report()["features"][1]["status"], "built");
    // 40 by 20 by 10.
    assert_eq!(m.volume(), 8000.0);

    // The width changes: the height and the depth follow.
    m.run(
        "sketch.set_dimension",
        json!({"sketch": sketch, "id": "c_w", "value": "60 mm"}),
    )
    .unwrap();
    assert!((m.volume() - 60.0 * 30.0 * 15.0).abs() < 1e-6);

    // The tree lists the equation.
    let tree = m.session.run(Actor::Cli, "model.tree", json!({})).unwrap();
    let linked = &tree["parts"][0]["equations"];
    assert_eq!(linked.as_array().unwrap().len(), 1, "{tree}");
    assert_eq!(linked[0]["key"], "D2@Sketch1");
    assert_eq!(linked[0]["uses"], json!(["D1@Sketch1"]));
    assert_eq!(linked[0]["value"]["value"], 30.0);
}

#[test]
fn renaming_a_sketch_or_a_dimension_rewrites_the_uses() {
    let mut m = Model::new("rename");
    let (sketch, extrude) = m.plate();
    m.run(
        "feature.rename",
        json!({"id": sketch, "name": "Base plate"}),
    )
    .unwrap();
    let depth = m.feature(&extrude)["definition"]["depth"].clone();
    assert_eq!(depth, "\"D2@Base plate\" / 2");
    assert_eq!(m.volume(), 8000.0);

    m.run(
        "sketch.set_dimension",
        json!({"sketch": sketch, "id": "c_w", "name": "width"}),
    )
    .unwrap();
    m.run(
        "sketch.set_dimension",
        json!({"sketch": sketch, "id": "c_h", "name": "height"}),
    )
    .unwrap();
    let stored = m.feature(&sketch)["definition"].clone();
    assert_eq!(stored["dimensions"][1]["value"], "width / 2", "{stored}");
    assert_eq!(
        m.feature(&extrude)["definition"]["depth"],
        "\"height@Base plate\" / 2"
    );
    assert_eq!(m.volume(), 8000.0);

    // A name is used once, and has to be a name.
    let twice = m.run(
        "sketch.set_dimension",
        json!({"sketch": sketch, "id": "c_h", "name": "width"}),
    );
    assert!(twice.unwrap_err().contains("already has"));
    let bad = m.run(
        "sketch.set_dimension",
        json!({"sketch": sketch, "id": "c_h", "name": "2 wide"}),
    );
    assert!(bad.unwrap_err().contains("not a valid name"));
}

#[test]
fn deleting_a_dimension_does_not_renumber_the_others() {
    let mut m = Model::new("numbers");
    // A sketch from an older file: its dimensions have no stored names, only positions.
    let sketch = m
        .run(
            "feature.create",
            json!({"type": "builtin/sketch", "definition": {"plane": {"datum": "XY"},
            "entities": [
                {"id": "e_a", "line": {"from": [0, 0], "to": [10, 0]}},
                {"id": "e_b", "line": {"from": [0, 5], "to": [20, 5]}},
                {"id": "e_c", "line": {"from": [0, 9], "to": [30, 9]}}
            ],
            "dimensions": [
                {"id": "c_a", "distance": {"of": ["e_a"]}, "value": "10 mm"},
                {"id": "c_b", "distance": {"of": ["e_b"]}, "value": "20 mm"},
                {"id": "c_c", "distance": {"of": ["e_c"]}, "value": "D2 + 10 mm"}
            ]}}),
        )
        .unwrap()["id"]
        .clone();
    assert!(
        m.feature(&sketch)["definition"]["dimensions"][1]
            .get("name")
            .is_none()
    );
    assert_eq!(m.report()["features"][0]["status"], "built");
    m.run("sketch.remove", json!({"sketch": sketch, "ids": ["c_a"]}))
        .unwrap();
    let stored = m.feature(&sketch)["definition"].clone();
    // The two that are left are still D2 and D3: their numbers did not move up.
    assert_eq!(stored["dimensions"][0]["name"], "D2", "{stored}");
    assert_eq!(stored["dimensions"][1]["name"], "D3", "{stored}");
    // A new one takes the first free number, which is the one that was freed.
    m.run(
        "sketch.add",
        json!({"sketch": sketch, "dimensions": [
            {"id": "c_n", "distance": {"of": ["e_a"]}, "value": "3 mm"}
        ]}),
    )
    .unwrap();
    let stored = m.feature(&sketch)["definition"].clone();
    assert_eq!(stored["dimensions"][2]["name"], "D1", "{stored}");
}

#[test]
fn a_circle_and_a_later_sketch_are_errors_on_the_sketch() {
    let mut m = Model::new("errors");
    let (sketch, extrude) = m.plate();
    m.run(
        "sketch.set_dimension",
        json!({"sketch": sketch, "id": "c_w", "value": "D2 * 2"}),
    )
    .unwrap();
    let report = m.report();
    let message = report["features"][0]["message"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_eq!(report["features"][0]["status"], "error", "{report}");
    assert!(message.contains("circle"), "{message}");
    m.session.undo().unwrap();
    assert_eq!(m.report()["features"][0]["status"], "built");

    // A feature cannot use a sketch that comes after it.
    m.run(
        "feature.edit",
        json!({"id": extrude, "definition": {"profile": {"sketch": sketch}, "depth": "D1@Later"}}),
    )
    .unwrap();
    let later = m
        .run(
            "feature.create",
            json!({"type": "builtin/sketch", "definition": {"plane": {"datum": "XY"}}}),
        )
        .unwrap()["id"]
        .clone();
    m.run("feature.rename", json!({"id": later, "name": "Later"}))
        .unwrap();
    m.run(
        "sketch.add",
        json!({"sketch": later, "entities": [{"id": "e_z", "line": {"from": [0, 0], "to": [5, 0]}}],
        "dimensions": [{"id": "c_z", "distance": {"of": ["e_z"]}, "value": "5 mm"}]}),
    )
    .unwrap();
    let report = m.report();
    let message = report["features"][1]["message"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(message.contains("comes later"), "{message}");
}

#[test]
fn names_and_equations_survive_saving_and_opening() {
    let folder = temp("roundtrip");
    let mut m = Model::new("roundtrip");
    let (sketch, extrude) = m.plate();
    let (before_sketch, before_extrude) = (m.feature(&sketch), m.feature(&extrude));
    m.session.save().unwrap();
    let path = m.session.folder().to_path_buf();
    drop(m);
    let mut session = Session::open(&path).unwrap();
    session.use_kernel(KernelChoice::Mock).unwrap();
    let part = session.run(Actor::Cli, "model.tree", json!({})).unwrap()["parts"][0]["id"].clone();
    let get = |session: &mut Session, id: &Value| {
        session
            .run(Actor::Cli, "feature.get", json!({"part": part, "id": id}))
            .unwrap()
    };
    assert_eq!(get(&mut session, &sketch), before_sketch);
    assert_eq!(get(&mut session, &extrude), before_extrude);
    let report = session.rebuild();
    assert_eq!(report["parts"][0]["bodies"][0]["volume"], 8000.0);
    // Saving what was opened writes the same files.
    assert!(session.matches_disk().unwrap());
    let _ = std::fs::remove_dir_all(folder);
}

#[test]
fn removing_dimension_used_by_another_dimension_is_refused() {
    let mut m = Model::new("remove-used-dim");
    let sketch = m
        .run(
            "feature.create",
            json!({"type": "builtin/sketch", "definition": {"plane": {"datum": "XY"}}}),
        )
        .unwrap()["id"]
        .clone();
    m.run(
        "sketch.add",
        json!({
            "sketch": sketch,
            "entities": [
                {"id": "e_a", "line": {"from": [0, 0], "to": [20, 0]}},
                {"id": "e_b", "line": {"from": [0, 10], "to": [40, 10]}}
            ],
            "dimensions": [
                {"id": "c_1", "distance": {"of": ["e_a"]}, "value": "20 mm"},
                {"id": "c_2", "distance": {"of": ["e_b"]}, "value": "D1 * 2"}
            ]
        }),
    )
    .unwrap();

    let before = m.feature(&sketch);
    let err = m
        .run("sketch.remove", json!({"sketch": sketch, "ids": ["c_1"]}))
        .unwrap_err();
    assert!(err.contains("D1") && err.contains("D2"), "{err}");
    assert_eq!(m.feature(&sketch), before);

    // Removing the dependent dimension works, and then D1 can be removed too.
    m.run("sketch.remove", json!({"sketch": sketch, "ids": ["c_2"]}))
        .unwrap();
    m.run("sketch.remove", json!({"sketch": sketch, "ids": ["c_1"]}))
        .unwrap();
}

#[test]
fn removing_dimension_used_by_extrude_is_refused() {
    let mut m = Model::new("remove-used-extrude");
    let sketch = m
        .run(
            "feature.create",
            json!({"type": "builtin/sketch", "definition": {"plane": {"datum": "XY"}}}),
        )
        .unwrap()["id"]
        .clone();
    m.run(
        "sketch.add",
        json!({
            "sketch": sketch,
            "entities": [
                {"id": "e_b", "line": {"from": [0, 0], "to": [40, 0]}},
                {"id": "e_r", "line": {"from": [40, 0], "to": [40, 20]}},
                {"id": "e_t", "line": {"from": [40, 20], "to": [0, 20]}},
                {"id": "e_l", "line": {"from": [0, 20], "to": [0, 0]}}
            ],
            "dimensions": [
                {"id": "c_w", "distance": {"of": ["e_b"]}, "value": "40 mm"}
            ]
        }),
    )
    .unwrap();
    m.run(
        "feature.create",
        json!({
            "type": "builtin/extrude",
            "definition": {"profile": {"sketch": sketch}, "depth": "D1@Sketch1 + 5"}
        }),
    )
    .unwrap();

    let before = m.feature(&sketch);
    let err = m
        .run("sketch.remove", json!({"sketch": sketch, "ids": ["c_w"]}))
        .unwrap_err();
    assert!(
        err.contains("D1") && err.contains("Extrude1") && err.contains("depth"),
        "{err}"
    );
    assert_eq!(m.feature(&sketch), before);
}

#[test]
fn removing_with_freeze_keeps_the_values_the_equations_had() {
    let mut m = Model::new("remove-freeze");
    let sketch = m
        .run(
            "feature.create",
            json!({"type": "builtin/sketch", "definition": {"plane": {"datum": "XY"}}}),
        )
        .unwrap()["id"]
        .clone();
    m.run(
        "sketch.add",
        json!({
            "sketch": sketch,
            "entities": [
                {"id": "e_a", "line": {"from": [0, 0], "to": [20, 0]}},
                {"id": "e_b", "line": {"from": [0, 10], "to": [40, 10]}}
            ],
            "dimensions": [
                {"id": "c_1", "distance": {"of": ["e_a"]}, "value": "20 mm"},
                {"id": "c_2", "distance": {"of": ["e_b"]}, "value": "D1 * 2"}
            ]
        }),
    )
    .unwrap();
    let extrude = m
        .run(
            "feature.create",
            json!({
                "type": "builtin/extrude",
                "definition": {"profile": {"sketch": sketch}, "depth": "D1@Sketch1 + 5"}
            }),
        )
        .unwrap()["id"]
        .clone();

    // Refused as before, and the message says how to go on.
    let err = m
        .run("sketch.remove", json!({"sketch": sketch, "ids": ["c_1"]}))
        .unwrap_err();
    assert!(err.contains("value kept"), "{err}");

    m.run(
        "sketch.remove",
        json!({"sketch": sketch, "ids": ["c_1"], "freeze_equations": true}),
    )
    .unwrap();
    let after = m.feature(&sketch);
    let dimensions = after["definition"]["dimensions"].as_array().unwrap();
    assert_eq!(dimensions.len(), 1, "{after}");
    // D2 still evaluates to 40 mm: its expression holds the number D1 had.
    assert_eq!(dimensions[0]["value"], "(20 mm) * 2", "{after}");
    let extrude = m.feature(&extrude);
    assert_eq!(extrude["definition"]["depth"], "(20 mm) + 5", "{extrude}");
}

/// Width `w`, height half of it, depth `t * 2`: one global variable drives a sketch
/// dimension and another a feature field.
fn driven(m: &mut Model) -> (Value, Value) {
    for (name, expr) in [("w", "40 mm"), ("t", "5 mm")] {
        m.session
            .run(
                Actor::Cli,
                "parameter.set",
                json!({"name": name, "expr": expr}),
            )
            .unwrap();
    }
    let (sketch, extrude) = m.plate();
    m.run(
        "sketch.set_dimension",
        json!({"sketch": sketch, "id": "c_w", "value": "w"}),
    )
    .unwrap();
    m.run(
        "feature.edit",
        json!({"id": extrude, "set": {"depth": "t * 2"}}),
    )
    .unwrap();
    (sketch, extrude)
}

fn listed(m: &mut Model) -> Value {
    m.session
        .run(Actor::Cli, "equations.list", json!({}))
        .unwrap()
}

fn row<'a>(list: &'a Value, key: &str, field: &str, is: &str) -> &'a Value {
    list[key]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r[field] == is)
        .unwrap_or_else(|| panic!("no {is} in {list}"))
}

#[test]
fn the_equations_list_says_what_uses_what_and_one_variable_rebuilds_the_part() {
    let mut m = Model::new("manager");
    let (_, _) = driven(&mut m);
    assert!((m.volume() - 40.0 * 20.0 * 10.0).abs() < 1e-6);

    let list = listed(&mut m);
    let w = row(&list, "globals", "name", "w");
    assert_eq!(w["used_by"], json!(["D1@Sketch1"]));
    let t = row(&list, "globals", "name", "t");
    assert_eq!(t["used_by"], json!(["Extrude1 depth"]));
    let width = row(&list, "equations", "label", "D1@Sketch1");
    assert_eq!(width["used_by"], json!(["D2@Sketch1"]));
    let depth = row(&list, "equations", "label", "Extrude1 depth");
    assert_eq!(depth["field"], json!("/depth"));
    assert_eq!(depth["value"]["value"], json!(10.0));

    m.session
        .run(
            Actor::Cli,
            "parameter.set",
            json!({"name": "w", "expr": "60 mm"}),
        )
        .unwrap();
    assert!((m.volume() - 60.0 * 30.0 * 10.0).abs() < 1e-6);
}

#[test]
fn a_used_variable_cannot_be_deleted_or_broken_and_renaming_it_keeps_every_value() {
    let mut m = Model::new("rename-global");
    let (sketch, extrude) = driven(&mut m);
    for name in ["w", "t"] {
        let refused = m
            .session
            .run(Actor::Cli, "parameter.delete", json!({"name": name}))
            .unwrap_err()
            .to_string();
        assert!(refused.contains("would break"), "{refused}");
    }
    // An angle where the sketch needs a length.
    let refused = m
        .session
        .run(
            Actor::Cli,
            "parameter.set",
            json!({"name": "w", "expr": "30 deg"}),
        )
        .unwrap_err()
        .to_string();
    assert!(refused.contains("D1@Sketch1"), "{refused}");

    for (old, new) in [("w", "width"), ("t", "thickness")] {
        m.session
            .run(
                Actor::Cli,
                "parameter.rename",
                json!({"name": old, "new_name": new}),
            )
            .unwrap();
    }
    assert_eq!(
        m.feature(&sketch)["definition"]["dimensions"][0]["value"],
        "width"
    );
    assert_eq!(m.feature(&extrude)["definition"]["depth"], "thickness * 2");
    assert!((m.volume() - 8000.0).abs() < 1e-6);
    let taken = m
        .session
        .run(
            Actor::Cli,
            "parameter.rename",
            json!({"name": "width", "new_name": "thickness"}),
        )
        .unwrap_err()
        .to_string();
    assert!(taken.contains("already"), "{taken}");
}
