//! The sketch editor, driven by pointer input as a hand would (R2-6).

mod common;

use std::path::PathBuf;

use collet_app_core::{Actor, Session};
use collet_ui::App;
use collet_ui::actions::Action;
use collet_ui::sketch::{self, Definition};
use common::{click, harness, history, view_rect};
use eframe::egui;
use egui::accesskit::Role;
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable as _;
use glam::DVec2;
use serde_json::{Value, json};

/// A project with one empty part.
fn empty(name: &str) -> PathBuf {
    let folder = std::env::temp_dir().join(format!("collet-sketch-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    let mut session = Session::create(&folder, "Sketching").expect("creates");
    session
        .run(Actor::Cli, "part.create", json!({"name": "Plate"}))
        .expect("a part");
    session.save().expect("saves");
    session.close().expect("closes");
    folder
}

fn settle(harness: &mut Harness<'_, App>) {
    harness.run();
    harness.run();
}

fn press(harness: &mut Harness<'_, App>, role: Role, label: &str) {
    harness.get_by_role_and_label(role, label).click();
    settle(harness);
}

/// Where sketch point `(x, y)` of the open sketch is on screen.
fn at(harness: &Harness<'_, App>, x: f64, y: f64) -> egui::Pos2 {
    let editor = harness
        .state()
        .model()
        .sketch
        .editor
        .as_ref()
        .expect("in a sketch");
    let point = editor.plane.at(DVec2::new(x, y));
    harness.state().view().on_screen(view_rect(harness), point)
}

fn click_at(harness: &mut Harness<'_, App>, x: f64, y: f64) {
    let pos = at(harness, x, y);
    // The pointer moves there first, as a hand would, so that snapping sees it.
    harness.hover_at(pos);
    settle(harness);
    click(harness, pos, egui::Modifiers::NONE);
    settle(harness);
}

/// Enters a new sketch on a datum plane, by the tree and the ribbon.
fn sketch_on(harness: &mut Harness<'_, App>, plane: &str) {
    press(harness, Role::Button, plane);
    press(harness, Role::Tab, "Sketch");
    press(harness, Role::Button, "Sketch");
    assert!(
        harness.state().model().sketch.editor.is_some(),
        "in a sketch"
    );
}

fn open_sketch(harness: &mut Harness<'_, App>) -> (String, String) {
    let editor = harness
        .state()
        .model()
        .sketch
        .editor
        .as_ref()
        .expect("in a sketch");
    (editor.part.clone(), editor.sketch.clone())
}

/// The stored definition of a sketch.
fn definition(harness: &mut Harness<'_, App>, part: &str, id: &str) -> Value {
    let session = harness
        .state_mut()
        .model_mut()
        .session
        .as_mut()
        .expect("open");
    session
        .run(Actor::User, "feature.get", json!({"part": part, "id": id}))
        .expect("the sketch")["definition"]
        .clone()
}

fn has(list: &Value, item: &Value) -> bool {
    list.as_array().is_some_and(|items| {
        items.iter().any(|c| {
            let mut c = c.clone();
            c.as_object_mut().map(|m| m.remove("id"));
            c == *item
        })
    })
}

#[test]
fn a_rectangle_drawn_from_the_origin_extrudes_to_its_drawn_size() {
    let mut harness = harness(Some(empty("rectangle")), false);
    settle(&mut harness);
    harness.get_by_label("Front Plane");
    harness.get_by_label("Right Plane");
    sketch_on(&mut harness, "Top Plane");
    let (part, sketch) = open_sketch(&mut harness);

    press(&mut harness, Role::Button, "Corner Rectangle");
    // Near the origin: it snaps there.
    click_at(&mut harness, 0.4, -0.3);
    click_at(&mut harness, 31.0, 17.0);
    let stored = definition(&mut harness, &part, &sketch);
    let lines: Vec<Value> = stored["entities"].as_array().expect("entities").clone();
    assert_eq!(lines.len(), 4, "{stored}");
    let first = lines[0]["id"].as_str().expect("present");
    assert_eq!(lines[0]["line"]["from"], json!([0.0, 0.0]));
    assert!(has(
        &stored["constraints"],
        &json!({"coincident": [format!("{first}.start"), "origin"]})
    ));
    let corner = &lines[1]["line"]["to"];
    let (w, h) = (
        corner[0].as_f64().expect("present"),
        corner[1].as_f64().expect("present"),
    );
    assert!(
        (w - 31.0).abs() < 0.5 && (h - 17.0).abs() < 0.5,
        "{w} × {h}"
    );
    // Only the size is free: it is under defined, in blue.
    harness.get_by_label("Under Defined");

    press(&mut harness, Role::Button, "Exit Sketch");
    assert!(harness.state().model().sketch.editor.is_none());
    press(&mut harness, Role::Tab, "Features");
    press(&mut harness, Role::Button, "Extruded Boss/Base");
    let depth = harness.get_by_role_and_label(Role::TextInput, "Depth");
    depth.click();
    harness.run();
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    harness.key_press(egui::Key::Backspace);
    harness
        .get_by_role_and_label(Role::TextInput, "Depth")
        .type_text("7 mm");
    settle(&mut harness);
    press(&mut harness, Role::Button, "OK");
    let volume = common::volume(&harness);
    assert!(
        (volume - w * h * 7.0).abs() < 1e-6 * volume,
        "{volume} against {}",
        w * h * 7.0
    );
}

#[test]
fn a_chain_of_lines_gets_horizontal_vertical_and_closes_on_its_start() {
    let mut harness = harness(Some(empty("chain")), false);
    settle(&mut harness);
    sketch_on(&mut harness, "Front Plane");
    let (part, sketch) = open_sketch(&mut harness);
    press(&mut harness, Role::Button, "Line");
    for (x, y) in [
        (5.0, 5.0),
        (25.0, 5.4),
        (25.3, 20.0),
        (5.0, 20.0),
        (5.2, 5.1),
    ] {
        click_at(&mut harness, x, y);
    }
    let stored = definition(&mut harness, &part, &sketch);
    let ids: Vec<&str> = stored["entities"]
        .as_array()
        .expect("present")
        .iter()
        .map(|e| e["id"].as_str().expect("present"))
        .collect();
    assert_eq!(ids.len(), 4, "{stored}");
    let c = &stored["constraints"];
    assert!(has(c, &json!({"horizontal": [ids[0]]})), "{c}");
    assert!(has(c, &json!({"vertical": [ids[1]]})), "{c}");
    assert!(has(c, &json!({"horizontal": [ids[2]]})), "{c}");
    for i in 0..3 {
        let joint =
            json!({"coincident": [format!("{}.end", ids[i]), format!("{}.start", ids[i + 1])]});
        assert!(has(c, &joint), "{joint} in {c}");
    }
    let closing = json!({"coincident": [format!("{}.end", ids[3]), format!("{}.start", ids[0])]});
    assert!(has(c, &closing), "{c}");
    // The chain ended there; the tool did not.
    let model = harness.state().model();
    let drawing = model
        .sketch
        .editor
        .as_ref()
        .expect("present")
        .drawing
        .as_ref()
        .expect("present");
    assert!(!drawing.busy());
    // Inference put the second point level with the first.
    let first = &stored["entities"][0]["line"];
    assert_eq!(first["to"][1], first["from"][1]);
}

#[test]
fn dimensions_added_by_command_turn_the_sketch_fully_defined() {
    let mut harness = harness(Some(empty("defined")), false);
    settle(&mut harness);
    sketch_on(&mut harness, "Right Plane");
    let (part, sketch) = open_sketch(&mut harness);
    press(&mut harness, Role::Button, "Corner Rectangle");
    click_at(&mut harness, 0.0, 0.0);
    click_at(&mut harness, 20.0, 12.0);
    let model = harness.state_mut().model_mut();
    let contents = sketch::contents(model).expect("a sketch");
    assert_eq!(contents.definition, Definition::Under(2));
    let ids: Vec<String> = contents.shapes.iter().map(|s| s.id.clone()).collect();
    let before: Vec<_> = ids
        .iter()
        .map(|id| sketch::entity_state(&contents, id))
        .collect();
    assert!(before.contains(&Definition::Under(1)));

    let added = model.apply(Action::run(
        "sketch.add",
        json!({"part": part, "sketch": sketch, "dimensions": [
            {"distance": {"of": [ids[0]]}, "value": "20 mm"},
            {"distance": {"of": [ids[1]]}, "value": "12 mm"}
        ]}),
    ));
    added.expect("dimensions");
    settle(&mut harness);
    harness.get_by_label("Fully Defined");
    let model = harness.state_mut().model_mut();
    let contents = sketch::contents(model).expect("a sketch");
    assert_eq!(contents.definition, Definition::Fully);
    for id in &ids {
        let state = sketch::entity_state(&contents, id);
        assert_eq!(state, Definition::Fully);
        for dark in [false, true] {
            assert_ne!(
                sketch::colour(state, dark),
                sketch::colour(Definition::Under(1), dark)
            );
        }
    }
}

#[test]
fn cancel_in_the_corner_leaves_the_project_as_before_entering() {
    let folder = common::project("sketch-cancel");
    let mut harness = harness(Some(folder), false);
    settle(&mut harness);
    let before = history(&harness);
    sketch_on(&mut harness, "Top Plane");
    press(&mut harness, Role::Button, "Circle");
    click_at(&mut harness, 60.0, 30.0);
    click_at(&mut harness, 70.0, 30.0);
    press(&mut harness, Role::Button, "Point");
    click_at(&mut harness, 80.0, 40.0);
    assert!(history(&harness).0 > before.0);
    press(&mut harness, Role::Button, "Cancel");
    // Something was drawn, so Cancel asks first (issue #245).
    press(&mut harness, Role::Button, "Discard changes");
    assert!(harness.state().model().sketch.editor.is_none());
    assert_eq!(history(&harness), before);
    assert_eq!(
        common::names(&harness),
        ["Outline", "Block", "Round corner"]
    );
}

#[test]
fn undo_escape_and_delete_inside_a_sketch() {
    let mut harness = harness(Some(empty("keys")), false);
    settle(&mut harness);
    sketch_on(&mut harness, "Top Plane");
    let (part, sketch) = open_sketch(&mut harness);
    let count = |harness: &mut Harness<'_, App>| {
        definition(harness, &part, &sketch)["entities"]
            .as_array()
            .map_or(0, Vec::len)
    };
    press(&mut harness, Role::Button, "Point");
    click_at(&mut harness, 10.0, 10.0);
    click_at(&mut harness, 20.0, 10.0);
    assert_eq!(count(&mut harness), 2);

    // Ctrl+Z takes back one step, and never the sketch itself.
    for left in [1, 0, 0] {
        harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
        settle(&mut harness);
        assert_eq!(count(&mut harness), left);
    }
    assert!(harness.state().model().sketch.editor.is_some());

    // Escape leaves the tool; a second one does not leave the sketch.
    click_at(&mut harness, 10.0, 10.0);
    harness.key_press(egui::Key::Escape);
    settle(&mut harness);
    let editor = harness
        .state()
        .model()
        .sketch
        .editor
        .as_ref()
        .expect("present");
    assert!(editor.drawing.is_none());
    harness.key_press(egui::Key::Escape);
    settle(&mut harness);
    assert!(harness.state().model().sketch.editor.is_some());

    // Without a tool a click selects, and Delete removes it.
    click_at(&mut harness, 10.0, 10.0);
    let editor = harness
        .state()
        .model()
        .sketch
        .editor
        .as_ref()
        .expect("present");
    assert!(!editor.selected.is_empty());
    harness.key_press(egui::Key::Delete);
    settle(&mut harness);
    assert_eq!(count(&mut harness), 0);
    assert!(harness.state().model().sketch.editor.is_some());
    assert!(common::names(&harness).contains(&"Sketch1".to_owned()));

    // Exit with nothing drawn drops a new sketch.
    press(&mut harness, Role::Button, "Exit");
    assert!(common::names(&harness).is_empty());
}

#[test]
fn an_existing_sketch_is_entered_from_the_tree() {
    let mut harness = harness(Some(common::project("sketch-edit")), false);
    settle(&mut harness);
    harness
        .get_by_role_and_label(Role::Button, "Outline")
        .click();
    settle(&mut harness);
    harness
        .get_by_role_and_label(Role::Button, "Outline")
        .click_secondary();
    settle(&mut harness);
    press(&mut harness, Role::Button, "Edit Sketch");
    let model = harness.state_mut().model_mut();
    assert_eq!(
        model.sketch.editor.as_ref().map(|e| e.name.as_str()),
        Some("Outline")
    );
    // Four free lines.
    let contents = sketch::contents(model).expect("a sketch");
    assert_eq!(contents.shapes.len(), 4);
    assert_eq!(contents.definition, Definition::Under(16));
    press(&mut harness, Role::Button, "Exit Sketch");
    assert!(harness.state().model().sketch.editor.is_none());
}

/// Pictures for the pull request: `COLLET_PICTURES=<folder>` and a graphics adapter.
#[test]
fn pictures_of_a_sketch_being_drawn() {
    let Some(out) = std::env::var_os("COLLET_PICTURES").map(PathBuf::from) else {
        return;
    };
    if !common::can_draw() {
        return;
    }
    for theme in ["Light", "Dark"] {
        let mut harness = harness(Some(common::project(&format!("sketch-{theme}"))), true);
        harness.set_size(egui::vec2(1280.0, 800.0));
        settle(&mut harness);
        harness.get_by_label("Tools").click();
        settle(&mut harness);
        harness.get_by_label("Options…").click();
        settle(&mut harness);
        harness.get_by_label(theme).click();
        settle(&mut harness);
        harness.key_press(egui::Key::Escape);
        settle(&mut harness);
        sketch_on(&mut harness, "Front Plane");
        press(&mut harness, Role::Button, "Corner Rectangle");
        click_at(&mut harness, 0.0, 0.0);
        click_at(&mut harness, 30.0, 20.0);
        press(&mut harness, Role::Button, "Line");
        click_at(&mut harness, 30.0, 20.0);
        click_at(&mut harness, 36.0, 24.0);
        let pos = at(&harness, 24.0, 24.3);
        harness.hover_at(pos);
        settle(&mut harness);
        let picture = harness.render().expect("renders");
        picture
            .save(out.join(format!("sketch-{}.png", theme.to_lowercase())))
            .expect("saves");
    }
}

#[test]
fn a_sketch_is_one_undo_step_after_exit() {
    let mut harness = harness(Some(empty("fold")), false);
    settle(&mut harness);
    let (before, _) = history(&harness);
    sketch_on(&mut harness, "Top Plane");
    press(&mut harness, Role::Button, "Point");
    for x in [10.0, 20.0, 30.0] {
        click_at(&mut harness, x, 10.0);
    }
    // Inside the sketch every drawing step is its own step.
    assert!(history(&harness).0 >= before + 4);
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
    settle(&mut harness);
    assert!(history(&harness).0 >= before + 3);
    click_at(&mut harness, 30.0, 10.0);

    press(&mut harness, Role::Button, "Exit Sketch");
    assert_eq!(history(&harness).0, before + 1);
    assert_eq!(
        harness.state().model().sketch_undo_label().as_deref(),
        Some("Sketch1")
    );
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
    settle(&mut harness);
    assert_eq!(history(&harness).0, before);
    assert!(common::names(&harness).is_empty());
}

/// #586: before the first feature, F brings the sketch back into the view.
#[test]
fn zoom_to_fit_finds_the_sketch_when_there_is_no_body() {
    use common::sketching::{at, click_at, empty, settle, sketch_on};

    let mut harness = harness(Some(empty("fit-sketch", &[])), false);
    settle(&mut harness);
    sketch_on(&mut harness, "Top Plane");
    press(&mut harness, Role::Button, "Corner Rectangle");
    click_at(&mut harness, 10.0, 10.0);
    click_at(&mut harness, 40.0, 30.0);
    harness.key_press(egui::Key::Escape);
    settle(&mut harness);
    // Zoom far in on an empty corner, until the rectangle is out of the view.
    let corner = view_rect(&harness).left_top() + egui::vec2(20.0, 60.0);
    harness.hover_at(corner);
    for _ in 0..30 {
        harness.event(egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Line,
            delta: egui::vec2(0.0, -3.0),
            modifiers: egui::Modifiers::NONE,
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Unknown,
        });
        harness.run();
    }
    let seen = |harness: &egui_kittest::Harness<'_, collet_ui::App>| {
        let view = view_rect(harness);
        view.contains(at(harness, 10.0, 10.0)) && view.contains(at(harness, 40.0, 30.0))
    };
    assert!(!seen(&harness), "the rectangle has left the view");
    harness.key_press(egui::Key::F);
    settle(&mut harness);
    assert!(seen(&harness), "and fit brings it back");
}

/// Once a feature is made from a sketch, the sketch is not left lit in the tree.
#[test]
fn a_new_feature_leaves_its_sketch_unlit() {
    use common::sketching::{click_at, empty, settle, sketch_on};

    let mut harness = harness(Some(empty("unlit-sketch", &[])), false);
    settle(&mut harness);
    sketch_on(&mut harness, "Top Plane");
    press(&mut harness, Role::Button, "Corner Rectangle");
    click_at(&mut harness, 10.0, 10.0);
    click_at(&mut harness, 40.0, 30.0);
    press(&mut harness, Role::Button, "Exit");
    settle(&mut harness);
    assert!(harness.state().model().selected.is_some(), "the sketch");
    press(&mut harness, Role::Tab, "Features");
    press(&mut harness, Role::Button, "Extruded Boss/Base");
    press(&mut harness, Role::Button, "OK");
    settle(&mut harness);
    assert_eq!(harness.state().model().selected, None);
}
