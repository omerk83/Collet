//! The hole panel (task 11-3): inputs that matter are shown, and one hole is edited on its
//! own. Needs OpenCASCADE; skipped without it.

mod common;

use collet_app_core::{Actor, KernelChoice, Session};
use collet_ui::actions::Action;
use collet_ui::sketch::tools::Tool;
use collet_ui::view3d::Named;
use collet_viewport::Kind;
use eframe::egui::accesskit::Role;
use egui_kittest::kittest::Queryable as _;
use serde_json::{Value, json};

use crate::common::{harness_with, project};

/// What the open panel holds for input `key`.
fn input(harness: &egui_kittest::Harness<'static, collet_ui::App>, key: &str) -> Option<Value> {
    let editing = harness.state().model().editing.as_ref();
    editing.and_then(|e| e.value(key).cloned())
}

#[test]
fn one_hole_is_changed_in_the_panel() {
    if !KernelChoice::Occt.available() {
        eprintln!("skipped: this build has no OpenCASCADE kernel");
        return;
    }
    let folder = project("hole-panel");
    let mut session = Session::open(&folder).expect("opens");
    let tree = session
        .run(Actor::Cli, "model.tree", json!({}))
        .expect("a tree");
    let part = tree["parts"][0]["id"].clone();
    session
        .run(
            Actor::Cli,
            "feature.create",
            json!({"part": part, "type": "builtin/sketch", "name": "Points",
                   "definition": {"plane": {"datum": "XY"}, "entities": [
                       {"id": "e_p1", "point": {"at": [10, 10]}},
                       {"id": "e_p2", "point": {"at": [30, 10]}}]}}),
        )
        .expect("a sketch");
    session.save().expect("saves");
    session.close().expect("closes");

    let mut harness = harness_with(Some(folder), false, KernelChoice::Occt);
    harness.run();
    let sketch = harness
        .state()
        .model()
        .rows()
        .iter()
        .find(|row| row.name == "Points")
        .expect("the sketch")
        .id
        .clone();
    let seed = json!({"points": {"sketch": sketch}, "flip": "yes"});
    let model = harness.state_mut().model_mut();
    model.start_create("builtin/hole", seed.as_object().expect("a map"));
    harness.run();
    harness.run();
    // Inputs that do not matter are not there.
    assert!(harness.query_by_label("Depth").is_none());
    assert!(harness.query_by_label("Diameter").is_none());
    assert!(harness.query_by_label("Plug depth").is_none());

    // Custom dimensions keep the drawing, and the sizes are typed on it.
    harness.get_by_label("Custom dimensions").click();
    harness.run();
    harness.run();
    harness.get_by_label("Diameter").focus();
    harness.run();
    assert!(harness.query_by_label("Counterbore diameter").is_none());
    harness.get_by_label("Custom dimensions").click();
    harness.run();
    harness.run();
    assert!(harness.query_by_label("Diameter").is_none());

    // Unticking goes back to the size it was, and a PEM hole has no custom sizes.
    harness
        .get_by_role_and_label(Role::ComboBox, "Standard")
        .click();
    harness.run();
    harness.get_by_label("ANSI inch").click();
    harness.run();
    harness.get_by_label("Custom dimensions").click();
    harness.run();
    harness.get_by_label("Custom dimensions").click();
    harness.run();
    assert_eq!(input(&harness, "size"), Some(json!("1/4-20")));
    harness.get_by_label("Custom dimensions").click();
    harness.run();
    harness.get_by_label("PEM").click();
    harness.run();
    harness.run();
    assert!(harness.query_by_label("Custom dimensions").is_none());
    assert_ne!(input(&harness, "size"), Some(json!("custom")));
    harness.get_by_label("Simple").click();
    harness.run();

    harness.get_by_label("Positions (2)").click();
    harness.run();
    harness.get_by_label("Drill hole 2").click();
    harness.run();
    harness.run();
    harness.get_by_label("OK").click();
    harness.run();
    harness.run();

    let session = harness
        .state_mut()
        .model_mut()
        .session
        .as_mut()
        .expect("open");
    let tree = session
        .run(Actor::Cli, "model.tree", json!({}))
        .expect("a tree");
    let hole = tree["parts"][0]["features"]
        .as_array()
        .expect("features")
        .last()
        .expect("the hole")
        .clone();
    let got = session
        .run(
            Actor::Cli,
            "feature.get",
            json!({"part": tree["parts"][0]["id"], "id": hole["id"]}),
        )
        .expect("the feature");
    let definition: Value = got["definition"].clone();
    assert_eq!(definition["overrides"], json!({"e_p2": {"skip": "yes"}}));
    assert_eq!(definition.get("depth"), None, "{definition}");
    assert_eq!(definition.get("plug_fit"), None, "{definition}");
}

/// As SolidWorks: on the Positions tab a click on a face starts the points there, and
/// leaving that sketch brings the panel back.
#[test]
fn holes_are_placed_by_clicking_a_face() {
    if !KernelChoice::Occt.available() {
        eprintln!("skipped: this build has no OpenCASCADE kernel");
        return;
    }
    let folder = project("hole-place");
    let mut harness = harness_with(Some(folder), false, KernelChoice::Occt);
    harness.run();
    let model = harness.state_mut().model_mut();
    let seed = json!({"kind": "counterbore"});
    model.start_create("builtin/hole", seed.as_object().expect("a map"));
    harness.run();
    harness.run();
    harness.get_by_label("Positions").click();
    harness.run();
    harness.get_by_label("Click a face to place holes on it.");

    let top = {
        let display = harness.state().model().display.as_ref().expect("built");
        let body = &display.bodies[0];
        let face = body
            .faces
            .iter()
            .find(|face| face.name.ends_with("/cap-end"))
            .expect("the top");
        Named {
            body: 0,
            part: body.part.clone(),
            kind: Kind::Face,
            name: face.name.clone(),
            reference: face.reference.clone(),
        }
    };
    harness.state_mut().model_mut().selection.items = vec![top];
    harness.run();
    harness.run();
    let model = harness.state().model();
    assert!(model.editing.is_none(), "the panel gives way to the sketch");
    let editor = model.sketch.editor.as_ref().expect("in a sketch");
    assert_eq!(editor.tool(), Some(Tool::Point));
    let sketch = editor.sketch.clone();

    // One point, as a click of the point tool makes it.
    let model = harness.state_mut().model_mut();
    let part = model
        .sketch
        .editor
        .as_ref()
        .expect("in a sketch")
        .part
        .clone();
    model.pending.push(Action::run(
        "sketch.add",
        json!({"part": part, "sketch": sketch, "entities": [{"point": {"at": [20, 10]}}]}),
    ));
    harness.run();
    harness.run();
    harness.state_mut().model_mut().exit_sketch(true);
    harness.run();
    harness.run();

    let editing = harness.state().model().editing.as_ref().expect("the panel");
    assert_eq!(editing.value("kind"), Some(&json!("counterbore")));
    assert_eq!(editing.value("points"), Some(&json!({"sketch": sketch})));
    harness.get_by_label("OK").click();
    harness.run();
    harness.run();
    let row = harness.state().model().rows().pop().expect("a feature");
    assert_eq!(row.feature_type, "builtin/hole");
    assert_eq!(row.status, "built");

    // A second hole: the sketch the first one used is not taken again, so a face can be
    // clicked. A curved face (the first hole's wall) keeps the panel and says why.
    let model = harness.state_mut().model_mut();
    model.start_create("builtin/hole", &serde_json::Map::new());
    harness.run();
    harness.run();
    harness.get_by_label("Positions").click();
    harness.run();
    harness.get_by_label("Click a face to place holes on it.");
    let wall = {
        let display = harness.state().model().display.as_ref().expect("built");
        let body = &display.bodies[0];
        let face = body
            .faces
            .iter()
            .find(|face| face.name.contains("e_") && face.name.contains(&row.id))
            .expect("the hole's wall");
        Named {
            body: 0,
            part: body.part.clone(),
            kind: Kind::Face,
            name: face.name.clone(),
            reference: face.reference.clone(),
        }
    };
    harness.state_mut().model_mut().selection.items = vec![wall];
    harness.run();
    harness.run();
    harness.get_by_label("Holes need a flat face. Click a flat one.");
    let model = harness.state().model();
    assert!(model.editing.is_some() && model.sketch.editor.is_none());
}
