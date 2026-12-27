//! Equations between dimensions (R8-12): a dimension typed with another one's name follows
//! it, in the window and in the file.

mod common;

use collet_ui::App;
use collet_ui::sketch::{self, geometry::Geom};
use common::sketching::{
    click_at, definition, empty, open_sketch, press, rectangle, settle, sketch_on,
};
use common::volume;
use eframe::egui;
use egui::accesskit::Role;
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable as _;
use serde_json::{Value, json};

fn stored(harness: &mut Harness<'_, App>) -> Value {
    let (part, sketch) = open_sketch(harness);
    definition(harness, &part, &sketch)
}

/// Width and height of the sketch's lines together.
fn size(harness: &mut Harness<'_, App>) -> (f64, f64) {
    let model = harness.state_mut().model_mut();
    let contents = sketch::contents(model).expect("a sketch");
    let points: Vec<_> = contents
        .shapes
        .iter()
        .filter_map(|s| match s.geom {
            Geom::Line(a, b) => Some([a, b]),
            _ => None,
        })
        .flatten()
        .collect();
    let range = |f: fn(&glam::DVec2) -> f64| {
        let low = points.iter().map(f).fold(f64::MAX, f64::min);
        let high = points.iter().map(f).fold(f64::MIN, f64::max);
        high - low
    };
    (range(|p| p.x), range(|p| p.y))
}

/// Where dimension `index` has its text on screen.
fn text_of(harness: &mut Harness<'_, App>, index: usize) -> egui::Pos2 {
    let at = stored(harness)["dimensions"][index]["at"].clone();
    let offset = glam::DVec2::new(at[0].as_f64().expect("x"), at[1].as_f64().expect("y"));
    let model = harness.state_mut().model_mut();
    let contents = sketch::contents(model).expect("a sketch");
    let measure = sketch::measure::Measure::of(&contents.dimensions[index], &contents.shapes)
        .expect("measures");
    let annotation = measure.annotation(measure.anchor() + offset, 0.1);
    common::sketching::at(harness, annotation.text_at.x, annotation.text_at.y)
}

fn type_into(harness: &mut Harness<'_, App>, label: &str, text: &str) {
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
}

#[test]
fn a_dimension_typed_with_the_name_of_another_follows_it() {
    let folder = empty("equations", &[]);
    let mut harness = common::harness(Some(folder.clone()), false);
    settle(&mut harness);
    sketch_on(&mut harness, "Top Plane");
    rectangle(&mut harness, (0.3, -0.2), (26.0, 12.0));

    // The bottom line is 30 mm: D1.
    press(&mut harness, Role::Button, "Smart Dimension");
    click_at(&mut harness, 13.0, 0.0);
    click_at(&mut harness, 13.0, -6.0);
    type_into(&mut harness, "Dimension value", "30 mm");
    harness.key_press(egui::Key::Enter);
    settle(&mut harness);
    assert_eq!(stored(&mut harness)["dimensions"][0]["name"], "D1");

    // The right line is half of it: type `=`, click D1, go on typing.
    click_at(&mut harness, 30.0, 7.0);
    click_at(&mut harness, 38.0, 7.0);
    type_into(&mut harness, "Dimension value", "=");
    let d1 = text_of(&mut harness, 0);
    harness.hover_at(d1);
    settle(&mut harness);
    common::click(&mut harness, d1, egui::Modifiers::NONE);
    settle(&mut harness);
    let typing = harness
        .state()
        .model()
        .sketch
        .editor
        .as_ref()
        .and_then(|e| e.typing.as_ref())
        .map(|t| t.text.clone());
    assert_eq!(typing.as_deref(), Some("D1"));
    harness
        .get_by_role_and_label(Role::TextInput, "Dimension value")
        .type_text(" / 2");
    harness.run();
    harness.key_press(egui::Key::Enter);
    settle(&mut harness);

    let now = stored(&mut harness);
    assert_eq!(now["dimensions"][1]["name"], "D2", "{now}");
    assert_eq!(now["dimensions"][1]["value"], "D1 / 2", "{now}");
    let (width, height) = size(&mut harness);
    assert!(
        (width - 30.0).abs() < 1e-6 && (height - 15.0).abs() < 1e-6,
        "{width} {height}"
    );
    // It is listed as an equation.
    let tree = harness
        .state_mut()
        .model_mut()
        .session
        .as_mut()
        .expect("open")
        .run(collet_app_core::Actor::User, "model.tree", json!({}))
        .expect("tree");
    assert_eq!(
        tree["parts"][0]["equations"][0]["key"], "D2@Sketch1",
        "{tree}"
    );

    // D1 changed in the left pane: D2 follows.
    harness.key_press(egui::Key::Escape);
    settle(&mut harness);
    let d1 = text_of(&mut harness, 0);
    harness.hover_at(d1);
    settle(&mut harness);
    common::click(&mut harness, d1, egui::Modifiers::NONE);
    settle(&mut harness);
    type_into(&mut harness, "Value", "40 mm");
    harness.key_press(egui::Key::Enter);
    settle(&mut harness);
    let (width, height) = size(&mut harness);
    assert!(
        (width - 40.0).abs() < 1e-6 && (height - 20.0).abs() < 1e-6,
        "{width} {height}"
    );
    assert_eq!(stored(&mut harness)["dimensions"][1]["value"], "D1 / 2");

    // After the sketch: an extrude may use the dimension too.
    press(&mut harness, Role::Button, "Exit Sketch");
    press(&mut harness, Role::Tab, "Features");
    press(&mut harness, Role::Button, "Extruded Boss/Base");
    type_into(&mut harness, "Depth", "D2@Sketch1 / 4");
    settle(&mut harness);
    press(&mut harness, Role::Button, "OK");
    let v = volume(&harness);
    assert!((v - 40.0 * 20.0 * 5.0).abs() < 1e-6 * v, "{v}");
    std::fs::remove_dir_all(&folder).ok();
}

/// SolidWorks: `=` starts an equation and lists the dimensions to use; `D1-10` and
/// `D2 = D1 -10` work too, and a bad value says what to type instead of failing the feature.
#[test]
fn equals_opens_a_list_of_dimensions_and_subtracting_works() {
    let folder = empty("equations-list", &[]);
    let mut harness = common::harness(Some(folder.clone()), false);
    settle(&mut harness);
    sketch_on(&mut harness, "Top Plane");
    rectangle(&mut harness, (0.3, -0.2), (26.0, 12.0));
    press(&mut harness, Role::Button, "Smart Dimension");
    click_at(&mut harness, 13.0, 0.0);
    click_at(&mut harness, 13.0, -6.0);
    type_into(&mut harness, "Dimension value", "30 mm");
    harness.key_press(egui::Key::Enter);
    settle(&mut harness);

    // The right line: `=` lists D1; picking it and typing `-10` gives 20.
    click_at(&mut harness, 30.0, 7.0);
    click_at(&mut harness, 38.0, 7.0);
    type_into(&mut harness, "Dimension value", "=");
    harness.get_by_label_contains("D1  =  30 mm").click();
    harness.run();
    harness
        .get_by_role_and_label(Role::TextInput, "Dimension value")
        .type_text("-10");
    harness.run();
    harness.key_press(egui::Key::Enter);
    settle(&mut harness);
    let now = stored(&mut harness);
    assert_eq!(now["dimensions"][1]["value"], "D1-10", "{now}");
    let (_, height) = size(&mut harness);
    assert!((height - 20.0).abs() < 1e-6, "{height}");

    // Editing D2 and typing the long form `D2 = D1 -5` works.
    harness.key_press(egui::Key::Escape);
    settle(&mut harness);
    let d2 = text_of(&mut harness, 1);
    harness.hover_at(d2);
    settle(&mut harness);
    common::click(&mut harness, d2, egui::Modifiers::NONE);
    settle(&mut harness);
    type_into(&mut harness, "Value", "D2 = D1 -5");
    harness.key_press(egui::Key::Enter);
    settle(&mut harness);
    let now = stored(&mut harness);
    assert_eq!(now["dimensions"][1]["value"], "D1 -5", "{now}");
    let (_, height) = size(&mut harness);
    assert!((height - 25.0).abs() < 1e-6, "{height}");
    std::fs::remove_dir_all(&folder).ok();
}

/// Deleting a dimension that an equation uses asks first: "Don't delete" keeps everything, and
/// "Delete, keep values" turns the equation into a number with the value it had.
#[test]
fn deleting_a_used_dimension_asks_and_keeps_the_values() {
    let folder = empty("equations-delete", &[]);
    let mut harness = common::harness(Some(folder.clone()), false);
    settle(&mut harness);
    sketch_on(&mut harness, "Top Plane");
    rectangle(&mut harness, (0.3, -0.2), (26.0, 12.0));
    press(&mut harness, Role::Button, "Smart Dimension");
    click_at(&mut harness, 13.0, 0.0);
    click_at(&mut harness, 13.0, -6.0);
    type_into(&mut harness, "Dimension value", "30 mm");
    harness.key_press(egui::Key::Enter);
    settle(&mut harness);
    click_at(&mut harness, 30.0, 7.0);
    click_at(&mut harness, 38.0, 7.0);
    type_into(&mut harness, "Dimension value", "=D1/2");
    harness.key_press(egui::Key::Enter);
    settle(&mut harness);
    harness.key_press(egui::Key::Escape);
    settle(&mut harness);

    let select_d1 = |harness: &mut Harness<'_, App>| {
        let d1 = text_of(harness, 0);
        harness.hover_at(d1);
        settle(harness);
        common::click(harness, d1, egui::Modifiers::NONE);
        settle(harness);
    };
    select_d1(&mut harness);
    harness.key_press(egui::Key::Delete);
    settle(&mut harness);
    // It asks, and "Don't delete" keeps both dimensions.
    press(&mut harness, Role::Button, "Don't delete");
    settle(&mut harness);
    assert_eq!(
        stored(&mut harness)["dimensions"].as_array().map(Vec::len),
        Some(2)
    );

    select_d1(&mut harness);
    harness.key_press(egui::Key::Delete);
    settle(&mut harness);
    press(&mut harness, Role::Button, "Delete, keep values");
    settle(&mut harness);
    let now = stored(&mut harness);
    assert_eq!(now["dimensions"].as_array().map(Vec::len), Some(1), "{now}");
    assert_eq!(now["dimensions"][0]["value"], "(30 mm)/2", "{now}");
    let (width, height) = size(&mut harness);
    assert!(
        (width - 30.0).abs() < 1e-3 && (height - 15.0).abs() < 1e-6,
        "{width} {height}"
    );
    std::fs::remove_dir_all(&folder).ok();
}
