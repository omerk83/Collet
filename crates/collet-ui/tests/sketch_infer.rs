//! Inference lines while drawing (R4-4): resting the pointer on a point wakes it, a point
//! drawn in line with it gets a relation to it, a point on a curve gets an on-curve relation,
//! and Ctrl turns all of it off.

mod common;

use collet_ui::App;
use common::harness;
use common::sketching::{
    at, click_at, click_at_with, definition, empty, open_sketch, press, settle, sketch_on,
};
use eframe::egui;
use egui::accesskit::Role;
use egui_kittest::Harness;
use serde_json::{Value, json};

fn has(list: &Value, item: &Value) -> bool {
    list.as_array().is_some_and(|items| {
        items.iter().any(|c| {
            let mut c = c.clone();
            c.as_object_mut().map(|m| m.remove("id"));
            c == *item
        })
    })
}

/// A sketch on the Front Plane with a level line from (0, 0) to (30, 0) and the Line tool
/// ready for a new chain. Returns the window, the part, the sketch and the line's id.
fn with_bottom_line(name: &str) -> (Harness<'static, App>, String, String, String) {
    let mut harness = harness(Some(empty(name, &[])), false);
    settle(&mut harness);
    sketch_on(&mut harness, "Front Plane");
    let (part, sketch) = open_sketch(&harness);
    press(&mut harness, Role::Button, "Line");
    click_at(&mut harness, 0.0, 0.0);
    click_at(&mut harness, 30.0, 0.2);
    harness.key_press(egui::Key::Escape);
    settle(&mut harness);
    let stored = definition(&mut harness, &part, &sketch);
    let bottom = stored["entities"][0]["id"].as_str().expect("id").to_owned();
    (harness, part, sketch, bottom)
}

/// Rests the pointer on sketch point (x, y) long enough to wake it.
fn wake(harness: &mut Harness<'_, App>, x: f64, y: f64) {
    harness.hover_at(at(harness, x, y));
    for _ in 0..12 {
        harness.run();
    }
}

#[test]
fn a_point_in_line_with_a_woken_point_gets_a_vertical_relation_to_it() {
    let (mut harness, part, sketch, bottom) = with_bottom_line("wake");
    click_at(&mut harness, 0.0, 20.0);
    wake(&mut harness, 30.0, 0.2);
    let woken = &harness
        .state()
        .model()
        .sketch
        .editor
        .as_ref()
        .expect("present")
        .wake
        .woken;
    assert!(woken.iter().any(|w| w.reference == format!("{bottom}.end")));
    // The end of the top line is above the end of the bottom line, by a little.
    click_at(&mut harness, 30.3, 19.8);
    let stored = definition(&mut harness, &part, &sketch);
    let top = stored["entities"][1].clone();
    let id = top["id"].as_str().expect("id");
    let c = &stored["constraints"];
    assert!(
        has(
            c,
            &json!({"vertical": [format!("{bottom}.end"), format!("{id}.end")]})
        ),
        "{c}"
    );
    assert!(has(c, &json!({"horizontal": [id]})), "{c}");
    assert!(
        (top["line"]["to"][0].as_f64().expect("x") - 30.0).abs() < 1e-3,
        "{top}"
    );
}

#[test]
fn ctrl_turns_inference_off() {
    let (mut harness, part, sketch, _) = with_bottom_line("ctrl");
    click_at(&mut harness, 0.0, 20.0);
    wake(&mut harness, 30.0, 0.2);
    click_at_with(&mut harness, 30.3, 19.8, egui::Modifiers::COMMAND);
    let stored = definition(&mut harness, &part, &sketch);
    let top = &stored["entities"][1];
    let to = &top["line"]["to"];
    assert!((to[0].as_f64().expect("x") - 30.3).abs() < 1e-3, "{top}");
    assert!((to[1].as_f64().expect("y") - 19.8).abs() < 1e-3, "{top}");
    let c = stored["constraints"].as_array().expect("present");
    let mine = format!("{}.end", top["id"].as_str().expect("id"));
    assert!(
        !c.iter().any(|c| c.to_string().contains(&mine)),
        "no relation for the end point: {c:?}"
    );
}

#[test]
fn the_end_point_of_a_line_snaps_to_a_point_as_coincident() {
    let (mut harness, part, sketch, bottom) = with_bottom_line("coincident");
    click_at(&mut harness, 15.0, 20.0);
    click_at(&mut harness, 29.8, 0.4);
    let stored = definition(&mut harness, &part, &sketch);
    let id = stored["entities"][1]["id"].as_str().expect("id");
    let c = &stored["constraints"];
    assert!(
        has(
            c,
            &json!({"coincident": [format!("{id}.end"), format!("{bottom}.end")]})
        ),
        "{c}"
    );
}

#[test]
fn a_point_on_a_line_gets_an_on_relation() {
    let mut harness = harness(Some(empty("on", &[])), false);
    settle(&mut harness);
    sketch_on(&mut harness, "Front Plane");
    let (part, sketch) = open_sketch(&harness);
    press(&mut harness, Role::Button, "Line");
    click_at(&mut harness, 0.0, 0.0);
    click_at(&mut harness, 30.0, 20.0);
    harness.key_press(egui::Key::Escape);
    settle(&mut harness);
    press(&mut harness, Role::Button, "Point");
    click_at(&mut harness, 9.0, 6.1);
    let stored = definition(&mut harness, &part, &sketch);
    let line = stored["entities"][0]["id"].as_str().expect("id");
    let id = stored["entities"][1]["id"].as_str().expect("id");
    let c = &stored["constraints"];
    assert!(has(c, &json!({"on": [id, line]})), "{c}");
}

#[test]
fn a_line_drawn_plumb_onto_another_line_gets_vertical_and_on_together() {
    let mut harness = harness(Some(empty("both", &[])), false);
    settle(&mut harness);
    sketch_on(&mut harness, "Front Plane");
    let (part, sketch) = open_sketch(&harness);
    press(&mut harness, Role::Button, "Line");
    click_at(&mut harness, 0.0, 5.0);
    click_at(&mut harness, 30.0, 20.0);
    harness.key_press(egui::Key::Escape);
    settle(&mut harness);
    // A new line from (10, 40) down towards the slanted one, a little off plumb; the other
    // line is at height 10 where x = 10.
    click_at(&mut harness, 10.0, 40.0);
    click_at(&mut harness, 10.3, 10.4);
    let stored = definition(&mut harness, &part, &sketch);
    let slanted = stored["entities"][0]["id"].as_str().expect("id").to_owned();
    let new = stored["entities"][1].clone();
    let id = new["id"].as_str().expect("id");
    let c = &stored["constraints"];
    assert!(has(c, &json!({"vertical": [id]})), "{c}");
    assert!(
        has(c, &json!({"on": [format!("{id}.end"), slanted]})),
        "{c}"
    );
    let to = &new["line"]["to"];
    assert!((to[0].as_f64().expect("x") - 10.0).abs() < 1e-3, "{new}");
    assert!((to[1].as_f64().expect("y") - 10.0).abs() < 1e-3, "{new}");
}
