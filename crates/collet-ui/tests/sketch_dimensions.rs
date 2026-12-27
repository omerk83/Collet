//! Sketch editor part 2 (R3-1): Smart Dimension, relations, construction geometry and
//! over-defining, driven by pointer and keys as a hand would.

mod common;

use std::path::PathBuf;

use collet_ui::App;
use collet_ui::sketch::{self, Definition};
use common::sketching::{
    click_at, click_at_with, definition, empty, entity_ids, open_sketch, press, rectangle, settle,
    sketch_on, type_value,
};
use common::{history, volume};
use eframe::egui;
use egui::accesskit::Role;
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable as _;
use serde_json::{Value, json};

fn definition_now(harness: &mut Harness<'_, App>) -> Value {
    let (part, sketch) = open_sketch(harness);
    definition(harness, &part, &sketch)
}

fn state(harness: &mut Harness<'_, App>) -> Definition {
    let model = harness.state_mut().model_mut();
    sketch::contents(model).expect("a sketch").definition
}

/// Smart Dimension on the line through `on`, placed at `place`, with value `value`.
fn dimension_line(harness: &mut Harness<'_, App>, on: (f64, f64), place: (f64, f64), value: &str) {
    click_at(harness, on.0, on.1);
    click_at(harness, place.0, place.1);
    type_value(harness, value);
}

fn extrude(harness: &mut Harness<'_, App>, depth: &str) {
    press(harness, Role::Tab, "Features");
    press(harness, Role::Button, "Extruded Boss/Base");
    harness
        .get_by_role_and_label(Role::TextInput, "Depth")
        .click();
    harness.run();
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    harness.key_press(egui::Key::Backspace);
    harness
        .get_by_role_and_label(Role::TextInput, "Depth")
        .type_text(depth);
    settle(harness);
    press(harness, Role::Button, "OK");
}

/// HANDOFF scenario 1 by hand: a rectangle from the origin, one side driven by a parameter,
/// fully defined, extruded; the parameter changed in the table, the volume follows.
#[test]
fn a_rectangle_dimensioned_by_hand_with_a_parameter_drives_the_extrude() {
    let folder = empty("scenario", &[("width", "30 mm")]);
    let mut harness = common::harness(Some(folder.clone()), false);
    settle(&mut harness);
    sketch_on(&mut harness, "Top Plane");
    rectangle(&mut harness, (0.3, -0.2), (26.0, 12.0));
    assert_eq!(state(&mut harness), Definition::Under(2));

    press(&mut harness, Role::Button, "Smart Dimension");
    // The bottom line, placed below it: its length, as the parameter.
    dimension_line(&mut harness, (13.0, 0.0), (13.0, -6.0), "width");
    // The right line, placed beside it: 15 mm (a plain number is in millimetres).
    // Where the right line is now that the width is driven.
    let right = 30.0;
    dimension_line(&mut harness, (right, 7.0), (right + 8.0, 7.0), "15");
    let stored = definition_now(&mut harness);
    let dimensions = stored["dimensions"].as_array().expect("dimensions");
    assert_eq!(dimensions.len(), 2, "{stored}");
    let ids = entity_ids(&stored);
    assert_eq!(dimensions[0]["distance"], json!({"of": [ids[0]]}));
    assert_eq!(dimensions[0]["value"], "width");
    assert_eq!(dimensions[1]["value"], "15");
    assert_eq!(state(&mut harness), Definition::Fully);
    harness.get_by_label("Fully Defined");

    // The dimension reads its value off the sketch.
    let model = harness.state_mut().model_mut();
    let contents = sketch::contents(model).expect("a sketch");
    let width = sketch::measure::Measure::of(&dimensions[0], &contents.shapes)
        .expect("measures")
        .value();
    assert!((width - 30.0).abs() < 1e-6, "{width}");

    press(&mut harness, Role::Button, "Exit Sketch");
    extrude(&mut harness, "7 mm");
    let v = volume(&harness);
    assert!((v - 30.0 * 15.0 * 7.0).abs() < 1e-6 * v, "{v}");

    // The parameter changed in the table: the volume follows.
    let field = |harness: &mut Harness<'_, App>, label: &str, text: &str| {
        harness
            .get_by_role_and_label(Role::TextInput, label)
            .click();
        harness.run();
        harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
        harness.run();
        harness
            .get_by_role_and_label(Role::TextInput, label)
            .type_text(text);
        harness.run();
        harness.key_press(egui::Key::Enter);
        settle(harness);
    };
    field(&mut harness, "width =", "42 mm");
    let v = volume(&harness);
    assert!((v - 42.0 * 15.0 * 7.0).abs() < 1e-6 * v, "{v}");
    std::fs::remove_dir_all(&folder).ok();
}

#[test]
fn a_conflicting_dimension_shows_red_and_one_undo_takes_it_back() {
    let folder = empty("conflict", &[]);
    let mut harness = common::harness(Some(folder.clone()), false);
    settle(&mut harness);
    sketch_on(&mut harness, "Front Plane");
    rectangle(&mut harness, (0.0, 0.0), (20.0, 10.0));
    press(&mut harness, Role::Button, "Smart Dimension");
    dimension_line(&mut harness, (10.0, 0.0), (10.0, -5.0), "20");
    let before = history(&harness);
    assert!(matches!(state(&mut harness), Definition::Under(1)));

    // The top line is as long as the bottom one already: 25 contradicts it.
    dimension_line(&mut harness, (10.0, 10.0), (10.0, 15.0), "25");
    assert_eq!(state(&mut harness), Definition::Over);
    let notice = harness.state().model().notice.clone().expect("a notice");
    assert!(
        notice.error && notice.text.starts_with("Over defined"),
        "{notice:?}"
    );
    harness.get_by_label("Over Defined");
    assert_eq!(history(&harness).0, before.0 + 1);

    harness.key_press(egui::Key::Escape);
    harness.key_press(egui::Key::Escape);
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
    settle(&mut harness);
    assert_eq!(history(&harness), before);
    assert!(matches!(state(&mut harness), Definition::Under(1)));
    std::fs::remove_dir_all(&folder).ok();
}

#[test]
fn a_dimension_is_changed_by_double_click_and_deleted_with_delete() {
    let folder = empty("edit-dimension", &[]);
    let mut harness = common::harness(Some(folder.clone()), false);
    settle(&mut harness);
    sketch_on(&mut harness, "Top Plane");
    press(&mut harness, Role::Button, "Circle");
    click_at(&mut harness, 10.0, 10.0);
    click_at(&mut harness, 15.0, 10.0);
    harness.key_press(egui::Key::Escape);
    settle(&mut harness);
    press(&mut harness, Role::Button, "Smart Dimension");
    click_at(&mut harness, 15.0, 10.0);
    click_at(&mut harness, 20.0, 16.0);
    type_value(&mut harness, "12");
    let stored = definition_now(&mut harness);
    let dimension = &stored["dimensions"][0];
    assert_eq!(
        dimension["diameter"],
        json!({"of": [entity_ids(&stored)[0]]})
    );
    let id = dimension["id"].as_str().expect("an id").to_owned();
    let radius = |harness: &mut Harness<'_, App>| {
        let model = harness.state_mut().model_mut();
        let contents = sketch::contents(model).expect("a sketch");
        match contents.shapes[0].geom {
            sketch::geometry::Geom::Circle { radius, .. } => radius,
            _ => panic!("a circle"),
        }
    };
    assert!((radius(&mut harness) - 6.0).abs() < 1e-9);

    // Out of the tool, then a double-click on the text opens its value.
    harness.key_press(egui::Key::Escape);
    settle(&mut harness);
    let at = &definition_now(&mut harness)["dimensions"][0]["at"];
    let text = glam::DVec2::new(at[0].as_f64().expect("x"), at[1].as_f64().expect("y"));
    let model = harness.state_mut().model_mut();
    let contents = sketch::contents(model).expect("a sketch");
    let measure =
        sketch::measure::Measure::of(&contents.dimensions[0], &contents.shapes).expect("measures");
    let place = measure.anchor() + text;
    let annotation = measure.annotation(place, 0.1);
    let pos = common::sketching::at(&harness, annotation.text_at.x, annotation.text_at.y);
    harness.hover_at(pos);
    settle(&mut harness);
    // Two clicks in quick succession (the harness' frames are a quarter of a second).
    harness
        .ctx
        .options_mut(|o| o.input_options.max_double_click_delay = 2.0);
    for _ in 0..2 {
        for pressed in [true, false] {
            harness.event(egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            });
        }
        harness.step();
    }
    settle(&mut harness);
    type_value(&mut harness, "8 mm");
    assert_eq!(
        definition_now(&mut harness)["dimensions"][0]["value"],
        "8 mm"
    );
    assert!((radius(&mut harness) - 4.0).abs() < 1e-9);

    // Selected by a click, removed by Delete.
    common::click(&mut harness, pos, egui::Modifiers::NONE);
    settle(&mut harness);
    let selected = harness
        .state()
        .model()
        .sketch
        .editor
        .as_ref()
        .map(|e| e.selected.clone());
    assert_eq!(selected, Some(vec![id]));
    harness.key_press(egui::Key::Delete);
    settle(&mut harness);
    assert_eq!(definition_now(&mut harness)["dimensions"], json!([]));
    std::fs::remove_dir_all(&folder).ok();
}

#[test]
fn relations_are_added_listed_and_deleted_from_the_left_pane() {
    let folder = empty("relations", &[]);
    let mut harness = common::harness(Some(folder.clone()), false);
    settle(&mut harness);
    sketch_on(&mut harness, "Top Plane");
    press(&mut harness, Role::Button, "Line");
    click_at(&mut harness, 0.0, 10.0);
    click_at(&mut harness, 20.0, 16.0);
    harness.key_press(egui::Key::Escape);
    click_at(&mut harness, 0.0, -10.0);
    click_at(&mut harness, 18.0, -2.0);
    harness.key_press(egui::Key::Escape);
    harness.key_press(egui::Key::Escape);
    settle(&mut harness);
    let ids = entity_ids(&definition_now(&mut harness));
    assert_eq!(ids.len(), 2);
    assert_eq!(definition_now(&mut harness).get("constraints"), None);

    // One line: Horizontal.
    click_at(&mut harness, 10.0, 13.0);
    harness.get_by_label("Add Relations");
    press(&mut harness, Role::Button, "Horizontal");
    let constraints = definition_now(&mut harness)["constraints"].clone();
    assert_eq!(constraints[0]["horizontal"], json!([ids[0]]));

    // Ctrl+click adds the second line: Parallel.
    let second = definition_now(&mut harness);
    let mid = |i: usize, k: usize| {
        let line = &second["entities"][i]["line"];
        let a = line["from"][k].as_f64().expect("present");
        let b = line["to"][k].as_f64().expect("present");
        (a + b) / 2.0
    };
    let (x0, y0) = (mid(0, 0), mid(0, 1));
    let (x1, y1) = (mid(1, 0), mid(1, 1));
    click_at(&mut harness, x0, y0);
    click_at_with(&mut harness, x1, y1, egui::Modifiers::COMMAND);
    let selected = harness
        .state()
        .model()
        .sketch
        .editor
        .as_ref()
        .map(|e| e.selected.len());
    assert_eq!(selected, Some(2));
    press(&mut harness, Role::Button, "Parallel");
    let constraints = definition_now(&mut harness)["constraints"].clone();
    assert_eq!(constraints[1]["parallel"], json!([ids[0], ids[1]]));
    // Both lines are now horizontal.
    let stored = definition_now(&mut harness);
    let model = harness.state_mut().model_mut();
    let contents = sketch::contents(model).expect("a sketch");
    for shape in &contents.shapes {
        if let sketch::geometry::Geom::Line(a, b) = shape.geom {
            assert!((a.y - b.y).abs() < 1e-9, "{stored}");
        }
    }

    // The relations of the selection are listed, each with Delete.
    harness.get_by_label("Existing Relations");
    let deletes = harness.query_all_by_label("Delete").count();
    assert_eq!(deletes, 2);
    harness
        .query_all_by_label("Delete")
        .next()
        .expect("a button")
        .click();
    settle(&mut harness);
    let left = definition_now(&mut harness)["constraints"]
        .as_array()
        .map_or(0, Vec::len);
    assert_eq!(left, 1);
    std::fs::remove_dir_all(&folder).ok();
}

#[test]
fn construction_geometry_is_left_out_of_the_profile_and_round_trips() {
    let folder = empty("construction", &[]);
    let mut harness = common::harness(Some(folder.clone()), false);
    settle(&mut harness);
    sketch_on(&mut harness, "Top Plane");
    rectangle(&mut harness, (0.0, 0.0), (20.0, 10.0));
    // A circle about the far corner, crossing two sides.
    press(&mut harness, Role::Button, "Circle");
    click_at(&mut harness, 20.0, 10.0);
    click_at(&mut harness, 26.0, 10.0);
    harness.key_press(egui::Key::Escape);
    harness.key_press(egui::Key::Escape);
    settle(&mut harness);
    let before = definition_now(&mut harness);
    let circle = entity_ids(&before)[4].clone();

    click_at(&mut harness, 26.0, 10.0);
    let selected = harness
        .state()
        .model()
        .sketch
        .editor
        .as_ref()
        .map(|e| e.selected.clone());
    assert_eq!(selected, Some(vec![circle.clone()]));
    harness
        .get_by_role_and_label(Role::CheckBox, "For construction")
        .click();
    settle(&mut harness);
    let flagged = definition_now(&mut harness);
    assert_eq!(flagged["entities"][4]["construction"], true);
    let model = harness.state_mut().model_mut();
    let contents = sketch::contents(model).expect("a sketch");
    assert!(contents.shapes[4].construction);

    // And back: the definition is exactly as before.
    harness
        .get_by_role_and_label(Role::CheckBox, "For construction")
        .click();
    settle(&mut harness);
    assert_eq!(definition_now(&mut harness), before);
    // The ribbon's toggle makes it construction again.
    press(&mut harness, Role::Button, "Construction Geometry");
    assert_eq!(
        definition_now(&mut harness)["entities"][4]["construction"],
        true
    );

    press(&mut harness, Role::Button, "Exit Sketch");
    extrude(&mut harness, "5 mm");
    let v = volume(&harness);
    let rectangle_area = {
        let corner = &flagged["entities"][1]["line"]["to"];
        corner[0].as_f64().expect("x") * corner[1].as_f64().expect("y")
    };
    assert!((v - rectangle_area * 5.0).abs() < 1e-6 * v, "{v}");
    std::fs::remove_dir_all(&folder).ok();
}

#[test]
fn while_sketching_the_ribbon_shows_only_sketch_tools() {
    let folder: PathBuf = common::project("r31-ribbon");
    let mut harness = common::harness(Some(folder.clone()), false);
    settle(&mut harness);
    press(&mut harness, Role::Button, "Block");
    harness.get_by_label("Suppress");
    sketch_on(&mut harness, "Top Plane");
    assert!(harness.query_by_label("Suppress").is_none());
    assert!(harness.query_by_label("Extruded Cut").is_none());
    harness.get_by_label("Smart Dimension");
    std::fs::remove_dir_all(&folder).ok();
}

/// Pictures for the pull request: `COLLET_PICTURES=<folder>` and a graphics adapter.
#[test]
fn pictures_of_a_dimensioned_sketch() {
    let Some(out) = std::env::var_os("COLLET_PICTURES").map(PathBuf::from) else {
        return;
    };
    if !common::can_draw() {
        return;
    }
    for theme in ["Light", "Dark"] {
        let folder = empty(&format!("pictures-{theme}"), &[("width", "30 mm")]);
        let mut harness = common::harness(Some(folder.clone()), true);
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
        rectangle(&mut harness, (0.0, 0.0), (26.0, 12.0));
        press(&mut harness, Role::Button, "Circle");
        click_at(&mut harness, 15.0, 7.5);
        click_at(&mut harness, 19.0, 7.5);
        harness.key_press(egui::Key::Escape);
        harness.key_press(egui::Key::Escape);
        settle(&mut harness);
        press(&mut harness, Role::Button, "Smart Dimension");
        dimension_line(&mut harness, (13.0, 0.0), (13.0, -6.0), "width");
        dimension_line(&mut harness, (30.0, 7.0), (38.0, 7.0), "15");
        dimension_line(&mut harness, (19.0, 7.5), (24.0, 13.0), "8");
        harness.key_press(egui::Key::Escape);
        settle(&mut harness);
        // A construction diagonal, selected, so the left pane shows its relations.
        press(&mut harness, Role::Button, "Line");
        click_at(&mut harness, 0.0, 0.0);
        click_at(&mut harness, 30.0, 15.0);
        harness.key_press(egui::Key::Escape);
        harness.key_press(egui::Key::Escape);
        settle(&mut harness);
        click_at(&mut harness, 10.0, 5.0);
        press(&mut harness, Role::Button, "Construction Geometry");
        click_at(&mut harness, 30.0, 4.0);
        let picture = harness.render().expect("renders");
        picture
            .save(out.join(format!("dimensions-{}.png", theme.to_lowercase())))
            .expect("saves");
        std::fs::remove_dir_all(&folder).ok();
    }
}

/// Issue #242: a value the sketch cannot be built with is refused where it is typed.
#[test]
fn a_dimension_of_zero_or_an_unknown_name_is_refused() {
    let folder = empty("badvalue", &[]);
    let mut harness = common::harness(Some(folder.clone()), false);
    settle(&mut harness);
    sketch_on(&mut harness, "Front Plane");
    rectangle(&mut harness, (0.0, 0.0), (20.0, 10.0));
    let before = history(&harness);
    press(&mut harness, Role::Button, "Smart Dimension");
    for bad in ["0", "-5", "abc"] {
        dimension_line(&mut harness, (10.0, 0.0), (10.0, -5.0), bad);
        assert_eq!(history(&harness).0, before.0, "{bad}");
        assert!(matches!(state(&mut harness), Definition::Under(_)), "{bad}");
        let notice = harness.state().model().notice.clone().expect("a notice");
        assert!(notice.error, "{notice:?}");
        let editor = harness
            .state()
            .model()
            .sketch
            .editor
            .as_ref()
            .expect("open");
        assert!(editor.typing.is_some(), "the field stays open for {bad}");
        harness.key_press(egui::Key::Escape);
        settle(&mut harness);
    }
    std::fs::remove_dir_all(&folder).ok();
}
