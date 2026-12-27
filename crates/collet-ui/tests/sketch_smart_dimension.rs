//! R4-5: Smart Dimension as in SolidWorks. The value field opens selected, a dimension is
//! edited from its menu and from the left pane, an over-defining dimension may be made
//! driven, the type of a distance follows the pointer or is locked, and where a dimension
//! was placed is kept in the file.

mod common;

use collet_ui::App;
use collet_ui::sketch::{self, Definition};
use common::history;
use common::sketching::{
    at, click_at, definition, empty, entity_ids, open_sketch, press, rectangle, settle, sketch_on,
};
use eframe::egui;
use egui::accesskit::Role;
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable as _;
use serde_json::{Value, json};

fn stored(harness: &mut Harness<'_, App>) -> Value {
    let (part, sketch) = open_sketch(harness);
    definition(harness, &part, &sketch)
}

fn state(harness: &mut Harness<'_, App>) -> Definition {
    let model = harness.state_mut().model_mut();
    sketch::contents(model).expect("a sketch").definition
}

fn right_click(harness: &mut Harness<'_, App>, pos: egui::Pos2) {
    harness.hover_at(pos);
    settle(harness);
    for pressed in [true, false] {
        harness.event(egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Secondary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        });
        harness.run();
    }
    settle(harness);
}

fn right_click_at(harness: &mut Harness<'_, App>, x: f64, y: f64) {
    let pos = at(harness, x, y);
    right_click(harness, pos);
}

/// Types into the open value field without selecting first: it opens with its text selected.
fn type_over(harness: &mut Harness<'_, App>, text: &str) {
    harness.run();
    harness
        .get_by_role_and_label(Role::TextInput, "Dimension value")
        .type_text(text);
    harness.run();
    harness.key_press(egui::Key::Enter);
    settle(harness);
}

/// Where the text of dimension number `index` is, in sketch coordinates.
fn text_of(harness: &mut Harness<'_, App>, index: usize) -> glam::DVec2 {
    let model = harness.state_mut().model_mut();
    let contents = sketch::contents(model).expect("a sketch");
    let item = &contents.dimensions[index];
    let measure = sketch::measure::Measure::of(item, &contents.shapes).expect("measures");
    let at = item["at"].as_array().expect("placed");
    let offset = glam::DVec2::new(at[0].as_f64().expect("x"), at[1].as_f64().expect("y"));
    measure.annotation(measure.anchor() + offset, 0.1).text_at
}

fn rectangle_sketch(name: &str) -> (std::path::PathBuf, Harness<'static, App>) {
    let folder = empty(name, &[]);
    let mut harness = common::harness(Some(folder.clone()), false);
    settle(&mut harness);
    sketch_on(&mut harness, "Front Plane");
    rectangle(&mut harness, (0.0, 0.0), (20.0, 10.0));
    press(&mut harness, Role::Button, "Smart Dimension");
    (folder, harness)
}

#[test]
fn the_value_field_opens_selected_and_the_placement_is_kept_in_the_file() {
    let (folder, mut harness) = rectangle_sketch("r45-select");
    click_at(&mut harness, 10.0, 0.0);
    click_at(&mut harness, 10.0, -5.0);
    // The text is selected, so typing replaces it.
    let field = harness.get_by_role_and_label(Role::TextInput, "Dimension value");
    assert_eq!(field.value().as_deref(), Some("20 mm"));
    type_over(&mut harness, "18");
    let now = stored(&mut harness);
    let dimension = &now["dimensions"][0];
    assert_eq!(dimension["value"], "18", "{now}");
    let place = dimension["at"].as_array().expect("a placement");
    assert!(place[0].as_f64().expect("x").abs() < 0.5, "{place:?}");
    assert!(
        (place[1].as_f64().expect("y") + 5.0).abs() < 0.5,
        "{place:?}"
    );
    std::fs::remove_dir_all(&folder).ok();
}

#[test]
fn a_dimension_is_edited_from_its_menu_and_from_the_left_pane() {
    let (folder, mut harness) = rectangle_sketch("r45-edit");
    click_at(&mut harness, 10.0, 0.0);
    click_at(&mut harness, 10.0, -5.0);
    type_over(&mut harness, "20");
    harness.key_press(egui::Key::Escape);
    settle(&mut harness);

    // Right-click on the text: "Edit value" opens the field, selected.
    let text_at = text_of(&mut harness, 0);
    right_click_at(&mut harness, text_at.x, text_at.y);
    press(&mut harness, Role::Button, "Edit value");
    type_over(&mut harness, "24");
    assert_eq!(stored(&mut harness)["dimensions"][0]["value"], "24");

    // Selected, its value is in a field of the left pane.
    // (The rectangle grew, and the text moved with it.)
    let text_at = text_of(&mut harness, 0);
    let pos = at(&harness, text_at.x, text_at.y);
    harness.hover_at(pos);
    settle(&mut harness);
    common::click(&mut harness, pos, egui::Modifiers::NONE);
    settle(&mut harness);
    harness
        .get_by_role_and_label(Role::TextInput, "Value")
        .click();
    harness.run();
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    harness
        .get_by_role_and_label(Role::TextInput, "Value")
        .type_text("26 mm");
    harness.run();
    harness.key_press(egui::Key::Enter);
    settle(&mut harness);
    assert_eq!(stored(&mut harness)["dimensions"][0]["value"], "26 mm");
    std::fs::remove_dir_all(&folder).ok();
}

#[test]
fn an_over_defining_dimension_may_be_made_driven() {
    let (folder, mut harness) = rectangle_sketch("r45-driven");
    click_at(&mut harness, 10.0, 0.0);
    click_at(&mut harness, 10.0, -5.0);
    type_over(&mut harness, "20");
    let before = history(&harness);

    // The top line is as long as the bottom one: 25 contradicts it, and the window asks.
    click_at(&mut harness, 10.0, 10.0);
    click_at(&mut harness, 10.0, 15.0);
    type_over(&mut harness, "25");
    assert_eq!(state(&mut harness), Definition::Over);
    harness.get_by_label("Make this dimension driven?");
    press(&mut harness, Role::Button, "Make driven");

    let now = stored(&mut harness);
    let dimensions = now["dimensions"].as_array().expect("dimensions");
    assert_eq!(dimensions.len(), 2, "{now}");
    assert_eq!(dimensions[1]["driven"], true, "{now}");
    assert!(dimensions[1].get("value").is_none(), "{now}");
    assert!(dimensions[1].get("at").is_some(), "{now}");
    assert_ne!(state(&mut harness), Definition::Over);
    // One step in the history, as for any other dimension.
    assert_eq!(history(&harness).0, before.0 + 1);

    // Its right-click menu turns it into a driving dimension again, with the measured value.
    harness.key_press(egui::Key::Escape);
    settle(&mut harness);
    let text_at = text_of(&mut harness, 1);
    right_click_at(&mut harness, text_at.x, text_at.y);
    press(&mut harness, Role::Button, "Driven");
    let back = stored(&mut harness);
    assert!(back["dimensions"][1].get("driven").is_none(), "{back}");
    assert_eq!(back["dimensions"][1]["value"], "20 mm", "{back}");
    std::fs::remove_dir_all(&folder).ok();
}

#[test]
fn leaving_it_over_defined_keeps_the_dimension() {
    let (folder, mut harness) = rectangle_sketch("r45-leave");
    click_at(&mut harness, 10.0, 0.0);
    click_at(&mut harness, 10.0, -5.0);
    type_over(&mut harness, "20");
    click_at(&mut harness, 10.0, 10.0);
    click_at(&mut harness, 10.0, 15.0);
    type_over(&mut harness, "25");
    press(&mut harness, Role::Button, "Leave over-defined");
    assert_eq!(state(&mut harness), Definition::Over);
    assert!(
        stored(&mut harness)["dimensions"][1]
            .get("driven")
            .is_none()
    );
    std::fs::remove_dir_all(&folder).ok();
}

#[test]
fn the_type_of_a_slanted_line_follows_the_pointer_until_a_right_click_locks_it() {
    let folder = empty("r45-lock", &[]);
    let mut harness = common::harness(Some(folder.clone()), false);
    settle(&mut harness);
    sketch_on(&mut harness, "Front Plane");
    press(&mut harness, Role::Button, "Line");
    click_at(&mut harness, 0.0, 0.0);
    click_at(&mut harness, 20.0, 10.0);
    harness.key_press(egui::Key::Escape);
    settle(&mut harness);
    press(&mut harness, Role::Button, "Smart Dimension");

    // Beside the line it is vertical.
    click_at(&mut harness, 10.0, 5.0);
    click_at(&mut harness, 28.0, 5.0);
    type_over(&mut harness, "10");
    let line = entity_ids(&stored(&mut harness))[0].clone();
    assert_eq!(
        stored(&mut harness)["dimensions"][0]["distance"],
        json!({"of": [format!("{line}.start"), format!("{line}.end")], "direction": "vertical"})
    );

    // Below it horizontal; a right-click locks that, wherever the pointer goes after.
    click_at(&mut harness, 10.0, 5.0);
    harness.hover_at(at(&harness, 10.0, -6.0));
    settle(&mut harness);
    right_click_at(&mut harness, 10.0, -6.0);
    assert!(
        common::notice(&harness).contains("locked: horizontal"),
        "{}",
        common::notice(&harness)
    );
    // Placed beside the line, where the pointer alone would say vertical.
    click_at(&mut harness, 28.0, 5.0);
    type_over(&mut harness, "20");
    assert_eq!(
        stored(&mut harness)["dimensions"][1]["distance"]["direction"],
        "horizontal"
    );

    // The lock was for that dimension; right-clicking twice leaves the pointer in charge.
    click_at(&mut harness, 10.0, 5.0);
    right_click_at(&mut harness, 10.0, -6.0);
    right_click_at(&mut harness, 10.0, -6.0);
    assert!(common::notice(&harness).contains("unlocked"));
    click_at(&mut harness, 10.0, -6.0);
    type_over(&mut harness, "20");
    assert_eq!(
        stored(&mut harness)["dimensions"][2]["distance"]["direction"],
        "horizontal"
    );
    std::fs::remove_dir_all(&folder).ok();
}

/// The corners of the sketch's lines.
fn corners(harness: &mut Harness<'_, App>) -> Vec<(f64, f64)> {
    let model = harness.state_mut().model_mut();
    let contents = sketch::contents(model).expect("a sketch");
    contents
        .shapes
        .iter()
        .filter_map(|s| match s.geom {
            sketch::geometry::Geom::Line(a, _) => Some((a.x, a.y)),
            _ => None,
        })
        .collect()
}

fn size(corners: &[(f64, f64)]) -> (f64, f64) {
    let span = |pick: fn(&(f64, f64)) -> f64| {
        let values = corners.iter().map(pick);
        values.clone().fold(f64::MIN, f64::max) - values.fold(f64::MAX, f64::min)
    };
    (span(|p| p.0), span(|p| p.1))
}

#[test]
fn the_first_dimension_scales_the_sketch_and_the_second_does_not() {
    let (folder, mut harness) = rectangle_sketch("first-scales");
    // The bottom side, 20 long, made 100: the other side goes from 10 to 50.
    click_at(&mut harness, 10.0, 0.0);
    click_at(&mut harness, 10.0, -8.0);
    let steps = history(&harness).0;
    type_over(&mut harness, "100");
    assert_eq!(history(&harness).0, steps + 1, "one step");
    let (width, height) = size(&corners(&mut harness));
    assert!((width - 100.0).abs() < 1e-6, "{width}");
    // The corners were clicked, so they are as exact as a point on screen.
    assert!((height - 50.0).abs() < 1e-4, "{height}");
    // A second one changes only what it measures.
    press(&mut harness, Role::Button, "Smart Dimension");
    press(&mut harness, Role::Button, "Smart Dimension");
    click_at(&mut harness, 100.0, 25.0);
    click_at(&mut harness, 108.0, 25.0);
    type_over(&mut harness, "20");
    let (width, height) = size(&corners(&mut harness));
    assert!((width - 100.0).abs() < 1e-6, "{width}");
    assert!((height - 20.0).abs() < 1e-6, "{height}");
    let _ = std::fs::remove_dir_all(&folder);
}
