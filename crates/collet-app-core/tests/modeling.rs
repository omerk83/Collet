//! The built-in features through a real session: commands in, geometry out.
#![allow(clippy::unwrap_used)]

use std::path::PathBuf;

use collet_app_core::{KernelChoice, Session};
use collet_commands::Actor;
use serde_json::{Value, json};

fn temp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("collet-modeling-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

struct Model {
    session: Session,
    part: Value,
}

fn rectangle(prefix: &str, x: f64, y: f64, w: f64, h: f64) -> Value {
    let p = [[x, y], [x + w, y], [x + w, y + h], [x, y + h]];
    Value::Array(
        (0..4)
            .map(|i| json!({"id": format!("e_{prefix}{}", i + 1), "line": {"from": p[i], "to": p[(i + 1) % 4]}}))
            .collect(),
    )
}

impl Model {
    fn new(name: &str) -> Model {
        Model::on(name, KernelChoice::Mock)
    }

    fn on(name: &str, kernel: KernelChoice) -> Model {
        let mut session = Session::create(&temp(name), "Test").unwrap();
        session.use_kernel(kernel).unwrap();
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

    fn create(&mut self, kind: &str, definition: Value) -> Result<Value, String> {
        self.run(
            "feature.create",
            json!({"type": kind, "definition": definition}),
        )
        .map(|r| r["id"].clone())
    }

    /// A 40 x 20 sketch on XY and an extrude with `extra` merged into its definition.
    fn plate(&mut self, extra: Value) -> (Value, Value) {
        let sketch = self
            .create(
                "builtin/sketch",
                json!({"plane": {"datum": "XY"}, "entities": rectangle("a", 0.0, 0.0, 40.0, 20.0)}),
            )
            .unwrap();
        let mut definition = json!({"profile": {"sketch": sketch}, "depth": "10 mm"});
        for (k, v) in extra.as_object().unwrap() {
            definition[k] = v.clone();
        }
        let extrude = self.create("builtin/extrude", definition).unwrap();
        (sketch, extrude)
    }

    fn part_report(&mut self) -> Value {
        self.session.rebuild()["parts"][0].clone()
    }

    fn volumes(&mut self) -> Vec<f64> {
        self.part_report()["bodies"]
            .as_array()
            .unwrap()
            .iter()
            .map(|b| b["volume"].as_f64().unwrap())
            .collect()
    }

    fn status(&mut self, index: usize) -> (String, String) {
        let f = &self.part_report()["features"][index];
        (
            f["status"].as_str().unwrap().to_owned(),
            f["message"].as_str().unwrap_or_default().to_owned(),
        )
    }
}

#[test]
fn sketch_and_extrude_make_the_plate() {
    let mut m = Model::new("plate");
    m.plate(json!({}));
    assert_eq!(m.volumes(), [8000.0]);
    let report = m.session.rebuild();
    assert_eq!(report["clean"], json!(true));
    assert_eq!(report["kernel"]["id"], json!("mock"));
    assert_eq!(report["parts"][0]["bodies"][0]["faces"], json!(6));
}

#[test]
fn depth_follows_a_parameter_and_undo_restores_the_geometry() {
    let mut m = Model::new("param");
    m.run(
        "parameter.set",
        json!({"name": "thickness", "expr": "10 mm"}),
    )
    .unwrap();
    m.plate(json!({"depth": "thickness * 2"}));
    assert_eq!(m.volumes(), [16000.0]);
    m.run(
        "parameter.set",
        json!({"name": "thickness", "expr": "0.5 cm"}),
    )
    .unwrap();
    assert_eq!(m.volumes(), [8000.0]);
    m.session.undo().unwrap();
    assert_eq!(m.volumes(), [16000.0]);
    // Inside an open transaction the working copy is what is built.
    m.session.begin(Actor::Cli, "Try").unwrap();
    let part = m.part.clone();
    m.session
        .execute(
            "parameter.set",
            json!({"part": part, "name": "thickness", "expr": "1 mm"}),
        )
        .unwrap();
    assert_eq!(m.volumes(), [1600.0]);
    m.session.abort().unwrap();
    assert_eq!(m.volumes(), [16000.0]);
}

#[test]
fn directions_and_region_choice() {
    let mut m = Model::new("regions");
    let mut entities = rectangle("a", 0.0, 0.0, 40.0, 20.0)
        .as_array()
        .unwrap()
        .clone();
    entities.extend(
        rectangle("b", 100.0, 0.0, 10.0, 10.0)
            .as_array()
            .unwrap()
            .clone(),
    );
    let sketch = m
        .create(
            "builtin/sketch",
            json!({"plane": {"datum": "XZ"}, "entities": entities}),
        )
        .unwrap();
    // Every region: two bodies.
    let all = m
        .create(
            "builtin/extrude",
            json!({"profile": {"sketch": sketch}, "depth": "10 mm", "direction": "symmetric"}),
        )
        .unwrap();
    assert_eq!(m.volumes(), [8000.0, 1000.0]);
    // One region, named by the entities of its outline in any order.
    m.run(
        "feature.edit",
        json!({"id": all, "set": {"profile": {"sketch": sketch, "regions": [["e_b3", "e_b1", "e_b2", "e_b4"]]}, "direction": "reverse"}}),
    )
    .unwrap();
    assert_eq!(m.volumes(), [1000.0]);
    // A region that is not there.
    m.run(
        "feature.edit",
        json!({"id": all, "set": {"profile": {"sketch": sketch, "regions": [["e_b1", "e_a2"]]}}}),
    )
    .unwrap();
    let (status, message) = m.status(1);
    assert_eq!(status, "error");
    assert!(
        message.contains("no closed region bounded by e_a2, e_b1"),
        "{message}"
    );
}

#[test]
fn an_open_sketch_or_a_bad_depth_is_an_error_on_the_extrude() {
    let mut m = Model::new("errors");
    let mut open = rectangle("a", 0.0, 0.0, 40.0, 20.0)
        .as_array()
        .unwrap()
        .clone();
    open.pop();
    let sketch = m
        .create(
            "builtin/sketch",
            json!({"plane": {"datum": "XY"}, "entities": open}),
        )
        .unwrap();
    let extrude = m
        .create(
            "builtin/extrude",
            json!({"profile": {"sketch": sketch}, "depth": "10 mm"}),
        )
        .unwrap();
    let (status, message) = m.status(1);
    assert_eq!(status, "error");
    assert!(
        message.contains("open at (0, 0), the end of `e_a1`"),
        "{message}"
    );
    assert_eq!(m.session.rebuild()["clean"], json!(false));

    m.run(
        "feature.edit",
        json!({"id": sketch, "set": {"entities": rectangle("a", 0.0, 0.0, 40.0, 20.0)}}),
    )
    .unwrap();
    assert_eq!(m.volumes(), [8000.0]);
    for (depth, expected) in [
        ("0 mm", "it must be more than zero"),
        ("-3 mm", "it must be more than zero"),
        ("30 deg", "expected a length"),
        ("nothing * 2", "nothing"),
    ] {
        m.run(
            "feature.edit",
            json!({"id": extrude, "set": {"depth": depth}}),
        )
        .unwrap();
        let (status, message) = m.status(1);
        assert_eq!(status, "error", "{depth}");
        assert!(message.contains(expected), "{depth}: {message}");
    }
}

#[test]
fn definitions_are_checked_when_a_feature_is_created() {
    let mut m = Model::new("check");
    let cases = [
        ("builtin/sketch", json!({}), "plane: missing"),
        (
            "builtin/sketch",
            json!({"plane": {"datum": "AB"}}),
            "plane.datum: expected XY, XZ or YZ",
        ),
        (
            "builtin/sketch",
            json!({"plane": {"datum": "XY"}, "index": 3}),
            "unknown key `index`",
        ),
        ("builtin/sketch", json!({"plane": {"face": 3}}), "plane: "),
        (
            "builtin/sketch",
            json!({"plane": {"datum": "XY"}, "entities": [{"id": "e_1"}]}),
            "entities[0]",
        ),
        (
            "builtin/extrude",
            json!({"depth": "1 mm"}),
            "profile: missing",
        ),
        (
            "builtin/extrude",
            json!({"profile": {"sketch": "nope"}, "depth": "1 mm"}),
            "profile.sketch",
        ),
        (
            "builtin/extrude",
            json!({"profile": {"sketch": "f_a"}}),
            "depth: missing",
        ),
        (
            "builtin/extrude",
            json!({"profile": {"sketch": "f_a"}, "depth": "1", "direction": "up"}),
            "direction: expected one of",
        ),
        (
            "builtin/extrude",
            json!({"profile": {"sketch": "f_a"}, "depth": "1", "operation": "weld"}),
            "operation: expected one of",
        ),
        (
            "builtin/extrude",
            json!({"profile": {"sketch": "f_a", "face": 2}, "depth": "1"}),
            "profile: unknown key `face`",
        ),
        (
            "builtin/extrude",
            json!({"profile": {"sketch": "f_a", "regions": []}, "depth": "1"}),
            "profile.regions",
        ),
    ];
    for (kind, definition, expected) in cases {
        let error = m
            .create(kind, definition.clone())
            .expect_err(&definition.to_string());
        assert!(error.contains(expected), "{definition}: {error}");
    }
    // A type this build does not have is kept as it is.
    m.create("script/acme/gear@1.0.0", json!({"teeth": 12}))
        .unwrap();
    // It is left out of the model, and says so.
    let (status, message) = m.status(0);
    assert_eq!(status, "error");
    assert!(message.contains("`acme` is not installed"), "{message}");
    // Keys come back in schema order; a number is accepted where an expression is expected.
    let sketch = m
        .create(
            "builtin/sketch",
            json!({"entities": [], "plane": {"datum": "XY"}}),
        )
        .unwrap();
    let id = m
        .create(
            "builtin/extrude",
            json!({"operation": "new", "depth": 5, "profile": {"sketch": sketch}}),
        )
        .unwrap();
    let got = m
        .session
        .run(Actor::Cli, "feature.get", json!({"part": m.part, "id": id}))
        .unwrap();
    let keys: Vec<&String> = got["definition"].as_object().unwrap().keys().collect();
    assert_eq!(keys, ["profile", "depth", "operation"]);
}

#[test]
fn a_sketch_on_a_face_and_what_the_test_kernel_cannot_do() {
    let mut m = Model::new("on-face");
    let (_, extrude) = m.plate(json!({}));
    let extrude = extrude.as_str().unwrap().to_owned();
    // A sketch on the top face; the boss is a second body.
    let on_top = m
        .create(
            "builtin/sketch",
            json!({"plane": {"face": format!("{extrude}/cap-end"), "hint": [20, 10, 10]},
                   "entities": rectangle("b", 5.0, 5.0, 10.0, 10.0)}),
        )
        .unwrap();
    let boss = m
        .create(
            "builtin/extrude",
            json!({"profile": {"sketch": on_top}, "depth": "5 mm"}),
        )
        .unwrap();
    assert_eq!(m.volumes(), [8000.0, 500.0]);
    let report = m.part_report();
    assert_eq!(
        report["features"][2]["references"],
        json!([{"name": format!("{extrude}/cap-end"), "outcome": "exact"}])
    );

    // Joining and cutting need booleans, which the test kernel does not have: the feature
    // says so and the part stays as it was.
    for operation in ["join", "cut", "intersect"] {
        m.run(
            "feature.edit",
            json!({"id": boss, "set": {"operation": operation}}),
        )
        .unwrap();
        let (status, message) = m.status(3);
        assert_eq!(status, "error", "{operation}");
        assert!(
            message.contains("does not support Boolean"),
            "{operation}: {message}"
        );
        assert_eq!(m.volumes(), [8000.0], "{operation}");
    }

    // A cut with nothing to cut is an error; a join with nothing to join to adds the body.
    let mut first = Model::new("first");
    let (_, only) = first.plate(json!({"operation": "cut"}));
    assert!(first.status(1).1.contains("there is no body to cut"));
    first
        .run(
            "feature.edit",
            json!({"id": only, "set": {"operation": "join"}}),
        )
        .unwrap();
    assert_eq!(first.volumes(), [8000.0]);
}

/// A rectangle drawn roughly and pinned down by constraints: `width` by 20.
fn driven_rectangle() -> Value {
    json!({
        "plane": {"datum": "XY"},
        "entities": [
            {"id": "e_a1", "line": {"from": [1, -1], "to": [35, 2]}},
            {"id": "e_a2", "line": {"from": [35, 2], "to": [37, 18]}},
            {"id": "e_a3", "line": {"from": [37, 18], "to": [-2, 22]}},
            {"id": "e_a4", "line": {"from": [-2, 22], "to": [1, -1]}}
        ],
        "constraints": [
            {"id": "c_1", "coincident": ["e_a1.end", "e_a2.start"]},
            {"id": "c_2", "coincident": ["e_a2.end", "e_a3.start"]},
            {"id": "c_3", "coincident": ["e_a3.end", "e_a4.start"]},
            {"id": "c_4", "coincident": ["e_a4.end", "e_a1.start"]},
            {"id": "c_5", "horizontal": ["e_a1"]},
            {"id": "c_6", "vertical": ["e_a2"]},
            {"id": "c_7", "horizontal": ["e_a3"]},
            {"id": "c_8", "vertical": ["e_a4"]},
            {"id": "c_9", "coincident": ["e_a1.start", "origin"]}
        ],
        "dimensions": [
            {"id": "c_w", "distance": {"of": ["e_a1"]}, "value": "width"},
            {"id": "c_h", "distance": {"of": ["e_a2"]}, "value": "20 mm"}
        ]
    })
}

#[test]
fn dimensions_drive_the_sketch_and_the_solid() {
    let mut model = Model::new("driven");
    model
        .run("parameter.set", json!({"name": "width", "expr": "40 mm"}))
        .unwrap();
    let sketch = model.create("builtin/sketch", driven_rectangle()).unwrap();
    model
        .create(
            "builtin/extrude",
            json!({"profile": {"sketch": sketch}, "depth": "10 mm"}),
        )
        .unwrap();
    let near = |a: f64, b: f64| (a - b).abs() < 1e-6;
    assert!(near(model.volumes()[0], 8000.0));
    let report = model.part_report();
    assert_eq!(
        report["features"][0]["sketch"]["degrees_of_freedom"],
        json!(0)
    );
    assert_eq!(report["features"][0]["sketch"]["free"], json!([]));
    // Where the sketch lies, so that a window can draw it.
    assert_eq!(
        report["features"][0]["sketch"]["plane"],
        json!({"origin": [0.0, 0.0, 0.0], "x": [1.0, 0.0, 0.0], "normal": [0.0, 0.0, 1.0]})
    );

    // The parameter, then the dimension itself.
    model
        .run("parameter.set", json!({"name": "width", "expr": "60 mm"}))
        .unwrap();
    assert!(near(model.volumes()[0], 12000.0));
    model
        .run(
            "sketch.set_dimension",
            json!({"sketch": sketch, "id": "c_h", "value": "width / 2"}),
        )
        .unwrap();
    assert!(near(model.volumes()[0], 18000.0));
    // The faces keep their names through all of it: they are named after the entities.
    let report = model.part_report();
    assert_eq!(report["bodies"][0]["faces"], json!(6));
    assert_eq!(report["clean"], json!(true));

    // Without the height the sketch still builds, where it was, and says what is loose.
    let removed = model
        .run("sketch.remove", json!({"sketch": sketch, "ids": ["c_h"]}))
        .unwrap();
    assert_eq!(removed["removed"], json!(["c_h"]));
    let report = model.part_report();
    let state = &report["features"][0]["sketch"];
    assert_eq!(state["degrees_of_freedom"], json!(1));
    assert_eq!(state["free"], json!(["e_a2", "e_a3", "e_a4"]));

    // A dimension that cannot hold: the sketch fails and names it; the extrude waits.
    let added = model
        .run(
            "sketch.add",
            json!({"sketch": sketch, "dimensions": [
                {"id": "c_h", "distance": {"of": ["e_a2"]}, "value": "20 mm"},
                {"distance": {"of": ["e_a3"]}, "value": "width + 5 mm"}
            ]}),
        )
        .unwrap();
    let extra = added["dimensions"][1].as_str().unwrap().to_owned();
    assert!(extra.starts_with("c_"));
    let report = model.part_report();
    assert_eq!(report["features"][0]["status"], json!("error"));
    let message = report["features"][0]["message"].as_str().unwrap();
    assert!(message.contains(&format!("`{extra}`")), "{message}");
    assert_eq!(report["features"][1]["status"], json!("waiting"));
    model.session.undo().unwrap();
    assert_eq!(model.part_report()["clean"], json!(true));

    // A dimension on a missing parameter says so.
    model
        .run(
            "sketch.set_dimension",
            json!({"sketch": sketch, "id": "c_w", "value": "length"}),
        )
        .unwrap();
    let report = model.part_report();
    let message = report["features"][0]["message"].as_str().unwrap();
    assert!(message.contains("length"), "{message}");
}

#[test]
fn sketch_commands_keep_the_sketch_whole() {
    let mut model = Model::new("sketchcmds");
    let sketch = model
        .create("builtin/sketch", json!({"plane": {"datum": "XY"}}))
        .unwrap();
    let added = model
        .run(
            "sketch.add",
            json!({"sketch": sketch,
                   "entities": [
                       {"circle": {"center": [20, 10], "radius": 5}},
                       {"id": "e_p1", "point": {"at": [1, 1]}}
                   ],
                   "constraints": [{"id": "c_1", "coincident": ["e_p1", "origin"]}]}),
        )
        .unwrap();
    let circle = added["entities"][0].as_str().unwrap().to_owned();
    assert!(circle.starts_with("e_"));
    model
        .run(
            "sketch.add",
            json!({"sketch": sketch, "dimensions": [
                {"id": "c_d", "diameter": {"of": [circle]}, "value": "12 mm"},
                {"id": "c_x", "distance": {"of": ["e_p1", format!("{circle}.center")]}, "value": "30 mm"}
            ]}),
        )
        .unwrap();
    let report = model.part_report();
    assert_eq!(report["features"][0]["status"], json!("built"));
    // The centre can still swing round the origin.
    assert_eq!(
        report["features"][0]["sketch"]["degrees_of_freedom"],
        json!(1)
    );

    // What is refused changes nothing.
    for (command, params, expect) in [
        (
            "sketch.add",
            json!({"sketch": sketch, "constraints": [{"id": "c_1", "coincident": ["e_p1", "origin"]}]}),
            "twice",
        ),
        (
            "sketch.add",
            json!({"sketch": sketch, "constraints": [{"horizontal": ["e_zz"]}]}),
            "e_zz",
        ),
        (
            "sketch.add",
            json!({"sketch": sketch, "constraints": [{"radius": {"of": [circle]}, "value": "5"}]}),
            "dimensions",
        ),
        (
            "sketch.remove",
            json!({"sketch": sketch, "ids": ["c_nope"]}),
            "c_nope",
        ),
        (
            "sketch.set_dimension",
            json!({"sketch": sketch, "id": "c_1", "value": "5"}),
            "c_1",
        ),
    ] {
        let error = model.run(command, params).unwrap_err();
        assert!(error.contains(expect), "{error}");
    }

    // Removing the circle takes its two dimensions with it.
    let removed = model
        .run("sketch.remove", json!({"sketch": sketch, "ids": [circle]}))
        .unwrap();
    assert_eq!(removed["removed"], json!([circle, "c_d", "c_x"]));
    let report = model.part_report();
    assert_eq!(
        report["features"][0]["sketch"]["degrees_of_freedom"],
        json!(0)
    );
}

#[test]
fn a_driven_dimension_shows_the_sketch_and_asks_nothing_of_it() {
    let mut model = Model::new("driven-shows");
    let sketch = model
        .create("builtin/sketch", json!({"plane": {"datum": "XY"}}))
        .unwrap();
    model
        .run(
            "sketch.add",
            json!({"sketch": sketch,
                   "entities": [{"id": "e_a1", "line": {"from": [0, 0], "to": [40, 0]}}],
                   "constraints": [{"id": "c_1", "horizontal": ["e_a1"]},
                                   {"id": "c_2", "fix": ["e_a1.start"], "at": [0, 0]}],
                   "dimensions": [{"id": "c_d1", "distance": {"of": ["e_a1"]}, "value": "30 mm"}]}),
        )
        .unwrap();
    // Fully defined. A second length would contradict the first: the sketch cannot build...
    model
        .run(
            "sketch.add",
            json!({"sketch": sketch,
                   "dimensions": [{"id": "c_d2", "distance": {"of": ["e_a1"]}, "value": "50 mm"}]}),
        )
        .unwrap();
    assert_eq!(model.part_report()["features"][0]["status"], json!("error"));
    // ...unless it is driven, which shows the measure and asks nothing of the line.
    model
        .run(
            "sketch.set_dimension",
            json!({"sketch": sketch, "id": "c_d2", "driven": true, "at": [1.5, -22]}),
        )
        .unwrap();
    let report = model.part_report();
    assert_eq!(report["features"][0]["status"], json!("built"), "{report}");
    assert_eq!(
        report["features"][0]["sketch"]["degrees_of_freedom"],
        json!(0)
    );
    let stored = model.run("feature.get", json!({"id": sketch})).unwrap();
    assert_eq!(
        stored["definition"]["dimensions"][1],
        json!({"id": "c_d2", "distance": {"of": ["e_a1"]}, "name": "D2", "driven": true, "at": [1.5, -22.0]})
    );
    // Driving again needs a value.
    let error = model
        .run(
            "sketch.set_dimension",
            json!({"sketch": sketch, "id": "c_d2", "driven": false}),
        )
        .unwrap_err();
    assert!(error.contains("needs a `value`"), "{error}");
}
