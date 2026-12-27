//! The Ellipse and Spline tools, driven by pointer and keys (task 12-1).

mod common;

use collet_ui::App;
use common::sketching::{at, click_at, definition, empty, open_sketch, press, settle, sketch_on};
use eframe::egui;
use egui::accesskit::Role;
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use serde_json::Value;

fn entities(harness: &mut Harness<'_, App>) -> Vec<Value> {
    let (part, sketch) = open_sketch(harness);
    definition(harness, &part, &sketch)["entities"]
        .as_array()
        .cloned()
        .unwrap_or_default()
}

#[test]
fn an_ellipse_and_a_spline_are_drawn_and_dragged_by_pointer() {
    let folder = empty("curves", &[]);
    let mut harness = common::harness(Some(folder.clone()), false);
    settle(&mut harness);
    sketch_on(&mut harness, "Front Plane");

    press(&mut harness, Role::Button, "Ellipse");
    click_at(&mut harness, -25.0, 0.0);
    click_at(&mut harness, -10.0, 0.0);
    click_at(&mut harness, -25.0, 8.0);
    harness.key_press(egui::Key::Escape);
    settle(&mut harness);
    let made = entities(&mut harness);
    assert_eq!(made.len(), 1);
    let ellipse = &made[0]["ellipse"];
    let length = |key: &str| {
        let p = |v: &Value, i: usize| v[i].as_f64().expect("a number");
        (p(&ellipse[key], 0) - p(&ellipse["center"], 0))
            .hypot(p(&ellipse[key], 1) - p(&ellipse["center"], 1))
    };
    assert!((length("major") - 15.0).abs() < 0.2, "{ellipse}");
    assert!((length("minor") - 8.0).abs() < 0.2, "{ellipse}");

    press(&mut harness, Role::Button, "Spline");
    for (x, y) in [(5.0, -8.0), (12.0, 10.0), (22.0, -6.0), (30.0, 6.0)] {
        click_at(&mut harness, x, y);
    }
    // Escape ends the spline and keeps it.
    harness.key_press(egui::Key::Escape);
    harness.key_press(egui::Key::Escape);
    settle(&mut harness);
    let made = entities(&mut harness);
    assert_eq!(made.len(), 2);
    let points = made[1]["spline"]["points"].as_array().expect("points");
    assert_eq!(points.len(), 4);

    // Its second point is dragged, and the others stay.
    let before = made[1]["spline"]["points"].clone();
    common::sketching::drag(&mut harness, (12.0, 10.0), (14.0, 14.0));
    let after = entities(&mut harness)[1]["spline"]["points"].clone();
    assert!(
        (after[1][1].as_f64().expect("y") - 14.0).abs() < 0.2,
        "{after}"
    );
    assert_eq!(after[0], before[0]);

    if let Ok(out) = std::env::var("COLLET_SHOTS") {
        harness.hover_at(at(&harness, 0.0, 25.0));
        settle(&mut harness);
        let picture = harness.render().expect("draws");
        picture
            .save(std::path::Path::new(&out).join("sketch-curves.png"))
            .expect("saves");
    }
    drop(harness);
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn text_is_typed_placed_and_changed() {
    let folder = empty("text", &[]);
    let mut harness = common::harness(Some(folder.clone()), false);
    settle(&mut harness);
    sketch_on(&mut harness, "Front Plane");

    press(&mut harness, Role::Button, "Sketch Text");
    retype(&mut harness, "PART 7");
    click_at(&mut harness, -20.0, 0.0);
    harness.key_press(egui::Key::Escape);
    settle(&mut harness);
    let made = entities(&mut harness);
    assert_eq!(made.len(), 1, "{made:?}");
    assert_eq!(made[0]["text"]["string"], "PART 7");
    assert_eq!(made[0]["text"]["height"], 5.0);

    // Selecting it by its anchor shows its fields again; Apply changes it.
    click_at(&mut harness, -20.0, 0.0);
    retype(&mut harness, "REV B");
    press(&mut harness, Role::Button, "Apply");
    let made = entities(&mut harness);
    assert_eq!(made[0]["text"]["string"], "REV B");

    if let Ok(out) = std::env::var("COLLET_SHOTS") {
        harness.hover_at(at(&harness, 0.0, 25.0));
        settle(&mut harness);
        let picture = harness.render().expect("draws");
        picture
            .save(std::path::Path::new(&out).join("sketch-text.png"))
            .expect("saves");
    }
    drop(harness);
    let _ = std::fs::remove_dir_all(&folder);
}

/// Replaces what the Sketch Text panel's text field holds.
fn retype(harness: &mut Harness<'_, App>, string: &str) {
    let field = harness.get_by_role_and_label(Role::MultilineTextInput, "Text");
    field.focus();
    settle(harness);
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    settle(harness);
    harness
        .get_by_role_and_label(Role::MultilineTextInput, "Text")
        .type_text(string);
    settle(harness);
}

/// Offset of an ellipse is one curve that follows it at its dimension's distance (#250).
#[test]
fn an_offset_curve_follows_its_dimension_and_outlives_its_source() {
    let folder = empty("linked", &[]);
    let mut harness = common::harness(Some(folder.clone()), false);
    settle(&mut harness);
    sketch_on(&mut harness, "Front Plane");
    let (part, sketch) = open_sketch(&harness);
    let run = |harness: &mut Harness<'_, App>, command: &str, mut params: Value| {
        params["part"] = serde_json::json!(part);
        params["sketch"] = serde_json::json!(sketch);
        harness
            .state_mut()
            .model_mut()
            .sketch_command(command, params)
            .expect("runs")
    };
    run(
        &mut harness,
        "sketch.add",
        serde_json::json!({"entities": [{"id": "e_o",
            "ellipse": {"center": [0, 0], "major": [20, 0], "minor": [0, 10]}}]}),
    );
    run(
        &mut harness,
        "sketch.offset",
        serde_json::json!({"entities": ["e_o"], "distance": "2 mm"}),
    );
    settle(&mut harness);
    let dimension = definition(&mut harness, &part, &sketch)["dimensions"][0]["id"].clone();
    let reach = |harness: &mut Harness<'_, App>| {
        let model = harness.state_mut().model_mut();
        let contents = collet_ui::sketch::contents(model).expect("a sketch");
        assert_eq!(contents.message, None);
        let measured = collet_ui::sketch::measure::Measure::of(
            &contents.dimension_list()[0],
            &contents.shapes,
        )
        .expect("drawn")
        .value();
        let copy = contents.shapes[1].geom.polyline();
        (copy.iter().map(|p| p.x).fold(f64::MIN, f64::max), measured)
    };
    let (far, measured) = reach(&mut harness);
    assert!(
        (far - 22.0).abs() < 1e-6 && (measured - 2.0).abs() < 1e-9,
        "{far} {measured}"
    );
    run(
        &mut harness,
        "sketch.set_dimension",
        serde_json::json!({"id": dimension, "value": "5 mm"}),
    );
    settle(&mut harness);
    let (far, measured) = reach(&mut harness);
    assert!(
        (far - 25.0).abs() < 1e-6 && (measured - 5.0).abs() < 1e-9,
        "{far} {measured}"
    );

    // The source is dragged by its major point and the copy goes along (#300).
    common::sketching::drag(&mut harness, (20.0, 0.0), (27.0, 0.0));
    let (far, _) = reach(&mut harness);
    assert!((far - 32.0).abs() < 0.3, "{far}");

    run(
        &mut harness,
        "sketch.remove",
        serde_json::json!({"ids": ["e_o"]}),
    );
    settle(&mut harness);
    let stored = definition(&mut harness, &part, &sketch);
    assert_eq!(stored["entities"].as_array().map(Vec::len), Some(1));
    assert!(stored["entities"][0]["offset_of"].is_null(), "{stored}");
    assert_eq!(stored["dimensions"].as_array().map(Vec::len), Some(0));
    drop(harness);
    let _ = std::fs::remove_dir_all(&folder);
}
