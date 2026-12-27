//! Selecting in a sketch (R4-2): a click picks a point, a line, an arc or a circle the same
//! way, in the SolidWorks style (Ctrl adds) or the Onshape style (a click adds), and
//! construction applies to every selected entity.

mod common;

use std::path::PathBuf;

use collet_app_core::KernelChoice;
use collet_ui::{App, Options};
use common::sketching::{
    click_at, click_at_with, definition, empty, open_sketch, press, rectangle, settle, sketch_on,
};
use eframe::egui;
use egui::accesskit::Role;
use egui_kittest::Harness;
use serde_json::Value;

/// The window on a project, with the sketch style of `style` (`"onshape"` or `"solidworks"`)
/// written to its settings file.
fn harness(name: &str, style: &str) -> (Harness<'static, App>, PathBuf) {
    let folder = empty(name, &[]);
    let settings =
        std::env::temp_dir().join(format!("collet-select-{name}-{}.json", std::process::id()));
    std::fs::write(&settings, format!("{{\"selection\": \"{style}\"}}")).expect("writes");
    let options = Options {
        project: Some(folder.clone()),
        kernel: Some(KernelChoice::Mock),
        settings: Some(settings),
    };
    let harness = Harness::builder()
        .with_size(egui::vec2(1100.0, 700.0))
        .build_eframe(|cc| App::new(cc, &options));
    (harness, folder)
}

/// The ids the sketch selects, in the order selected.
fn selected(harness: &Harness<'_, App>) -> Vec<String> {
    harness
        .state()
        .model()
        .sketch
        .editor
        .as_ref()
        .expect("in a sketch")
        .selected
        .clone()
}

/// The id of the stored line between two points, either way round.
fn line(definition: &Value, a: (f64, f64), b: (f64, f64)) -> String {
    let at = |v: &Value| (v[0].as_f64().expect("x"), v[1].as_f64().expect("y"));
    definition["entities"]
        .as_array()
        .expect("entities")
        .iter()
        .find(|e| {
            let Some(line) = e.get("line") else {
                return false;
            };
            // The solver leaves a few millionths of slack in the stored points.
            let near =
                |p: (f64, f64), q: (f64, f64)| (p.0 - q.0).abs() < 1e-3 && (p.1 - q.1).abs() < 1e-3;
            let (from, to) = (at(&line["from"]), at(&line["to"]));
            (near(from, a) && near(to, b)) || (near(from, b) && near(to, a))
        })
        .and_then(|e| e["id"].as_str())
        .unwrap_or_else(|| panic!("no line {a:?} {b:?} in {definition}"))
        .to_owned()
}

fn is_construction(definition: &Value, id: &str) -> bool {
    definition["entities"]
        .as_array()
        .expect("entities")
        .iter()
        .find(|e| e["id"] == id)
        .is_some_and(|e| e["construction"] == true)
}

/// A 20 × 10 rectangle on the top plane, with the sketch open; its stored definition.
fn rectangle_sketch(harness: &mut Harness<'_, App>) -> Value {
    settle(harness);
    sketch_on(harness, "Top Plane");
    rectangle(harness, (0.0, 0.0), (20.0, 10.0));
    let (part, sketch) = open_sketch(harness);
    definition(harness, &part, &sketch)
}

#[test]
fn construction_applies_to_every_selected_line_even_when_a_corner_is_picked() {
    let (mut harness, folder) = harness("construction", "solidworks");
    let stored = rectangle_sketch(&mut harness);
    let top = line(&stored, (0.0, 10.0), (20.0, 10.0));
    let right = line(&stored, (20.0, 0.0), (20.0, 10.0));
    let bottom = line(&stored, (0.0, 0.0), (20.0, 0.0));

    // The top line by its middle, then Ctrl-click on the corner it shares with the right line:
    // the corner is picked as a point of the right line, which must count as the right line.
    click_at(&mut harness, 10.0, 10.0);
    click_at_with(&mut harness, 20.0, 10.0, egui::Modifiers::COMMAND);
    let picked = selected(&harness);
    assert_eq!(picked.len(), 2, "{picked:?}");
    assert!(picked.contains(&top), "{picked:?}");
    assert!(
        picked.iter().any(|id| id.starts_with(&right)),
        "a point of the right line: {picked:?}"
    );

    press(&mut harness, Role::Button, "Construction Geometry");
    let (part, sketch) = open_sketch(&harness);
    let after = definition(&mut harness, &part, &sketch);
    assert!(is_construction(&after, &top), "top: {after}");
    assert!(is_construction(&after, &right), "right: {after}");
    assert!(!is_construction(&after, &bottom), "bottom: {after}");
    std::fs::remove_dir_all(&folder).ok();
}

#[test]
fn solidworks_click_selects_one_and_ctrl_adds_or_takes_out() {
    let (mut harness, folder) = harness("solidworks", "solidworks");
    let stored = rectangle_sketch(&mut harness);
    let bottom = line(&stored, (0.0, 0.0), (20.0, 0.0));
    let left = line(&stored, (0.0, 0.0), (0.0, 10.0));

    // A line: a plain click selects it alone.
    click_at(&mut harness, 10.0, 0.0);
    assert_eq!(selected(&harness), vec![bottom.clone()]);
    click_at(&mut harness, 0.0, 5.0);
    assert_eq!(selected(&harness), vec![left.clone()]);

    // A point: a plain click selects it too, as a line is selected.
    click_at(&mut harness, 20.0, 10.0);
    let point = selected(&harness);
    assert_eq!(point.len(), 1, "{point:?}");
    assert!(point[0].contains('.'), "a point reference: {point:?}");

    // Ctrl adds the line and takes it out again; Escape clears.
    click_at_with(&mut harness, 0.0, 5.0, egui::Modifiers::COMMAND);
    assert_eq!(selected(&harness), vec![point[0].clone(), left.clone()]);
    click_at_with(&mut harness, 0.0, 5.0, egui::Modifiers::COMMAND);
    assert_eq!(selected(&harness), vec![point[0].clone()]);
    harness.key_press(egui::Key::Escape);
    settle(&mut harness);
    assert!(selected(&harness).is_empty());

    // A click on empty space clears.
    click_at(&mut harness, 0.0, 5.0);
    click_at(&mut harness, 30.0, 15.0);
    assert!(selected(&harness).is_empty());
    std::fs::remove_dir_all(&folder).ok();
}

#[test]
fn onshape_click_adds_and_empty_space_clears() {
    let (mut harness, folder) = harness("onshape", "onshape");
    let stored = rectangle_sketch(&mut harness);
    let bottom = line(&stored, (0.0, 0.0), (20.0, 0.0));
    let left = line(&stored, (0.0, 0.0), (0.0, 10.0));

    click_at(&mut harness, 10.0, 0.0);
    click_at(&mut harness, 0.0, 5.0);
    assert_eq!(selected(&harness), vec![bottom.clone(), left.clone()]);

    // A point adds too, with no Ctrl.
    click_at(&mut harness, 20.0, 10.0);
    assert_eq!(selected(&harness).len(), 3, "{:?}", selected(&harness));

    // A click on a selected item takes it out.
    click_at(&mut harness, 10.0, 0.0);
    assert_eq!(selected(&harness).len(), 2, "{:?}", selected(&harness));
    assert!(!selected(&harness).contains(&bottom));

    // A click on empty space clears; Escape clears too.
    click_at(&mut harness, 30.0, 15.0);
    assert!(selected(&harness).is_empty());
    click_at(&mut harness, 10.0, 0.0);
    harness.key_press(egui::Key::Escape);
    settle(&mut harness);
    assert!(selected(&harness).is_empty());
    std::fs::remove_dir_all(&folder).ok();
}

#[test]
fn an_arc_and_a_circle_are_picked_by_a_click_on_them() {
    let (mut harness, folder) = harness("curves", "solidworks");
    settle(&mut harness);
    sketch_on(&mut harness, "Top Plane");

    press(&mut harness, Role::Button, "Circle");
    click_at(&mut harness, 5.0, 5.0);
    click_at(&mut harness, 9.0, 5.0);
    harness.key_press(egui::Key::Escape);
    settle(&mut harness);

    press(&mut harness, Role::Button, "Centerpoint Arc");
    click_at(&mut harness, 30.0, 5.0);
    click_at(&mut harness, 34.0, 5.0);
    click_at(&mut harness, 30.0, 9.0);
    harness.key_press(egui::Key::Escape);
    settle(&mut harness);

    let (part, sketch) = open_sketch(&harness);
    let stored = definition(&mut harness, &part, &sketch);
    let entities = stored["entities"].as_array().expect("entities");
    let circle = entities
        .iter()
        .find(|e| e.get("circle").is_some())
        .and_then(|e| e["id"].as_str())
        .expect("a circle")
        .to_owned();
    let arc = entities
        .iter()
        .find(|e| e.get("arc").is_some())
        .and_then(|e| e["id"].as_str())
        .expect("an arc")
        .to_owned();

    // On the circle, away from its centre; on the arc, halfway between its ends.
    let at = |c: (f64, f64), r: f64| (c.0 + r * 0.707, c.1 + r * 0.707);
    let (x, y) = at((5.0, 5.0), 4.0);
    click_at(&mut harness, x, y);
    assert_eq!(selected(&harness), vec![circle]);
    let (x, y) = at((30.0, 5.0), 4.0);
    click_at(&mut harness, x, y);
    assert_eq!(selected(&harness), vec![arc]);
    std::fs::remove_dir_all(&folder).ok();
}
